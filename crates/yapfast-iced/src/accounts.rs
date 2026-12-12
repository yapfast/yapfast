//! Manage Accounts: the dialog that lists the Discord accounts linked on
//! this device, each but the one in use with Switch, each with a menu to
//! log it out, and "Add an account", which links another beside them with
//! the sign-in screen's steps (`signin::link_panel`), worded as Discord's
//! client words them. In a build with Fluxer its accounts are listed the
//! same way, Switch choosing whose guilds the rail shows, and adding one
//! shows Fluxer's sign-in form (`fluxer::form`). The core keeps whether
//! it's open and whose menu is open (`AppState::manage_accounts`); this
//! keeps the Add Account step and draws them.

use iced::{
    Alignment, Element, Length, Padding, Task,
    widget::{column, container, row, text},
};
use yapfast_core::application::{Action, AppState};

use crate::{
    app::{App, Message},
    controls::{self, Check, Item, Kind, Light, action},
    ctx::Ctx,
    fonts::{BOLD, SEMIBOLD},
    pictures::Icon,
    style::rounded,
};

/// Adding a Discord account: named so beside Fluxer's.
pub const ADD_DISCORD: &str = if cfg!(feature = "fluxer") {
    "Add a Discord account"
} else {
    "Add an account"
};

/// How wide the dialog is, at most.
const WIDTH: f32 = 480.0;
/// An account's card, and the menu that opens under it.
const CARD: f32 = 64.0;
const MENU: f32 = 200.0;

/// What's done in the dialog.
#[derive(Clone, Debug)]
pub enum Event {
    /// Make the account the one in use.
    Switch(String),
    /// Show this Fluxer account's guilds in the rail.
    #[cfg(feature = "fluxer")]
    SwitchFluxer(yapfast_core::fluxer::AccountId),
    #[cfg(feature = "fluxer")]
    LogOutFluxer(yapfast_core::fluxer::AccountId),
    /// Open Add Account's step with Fluxer's sign-in form.
    #[cfg(feature = "fluxer")]
    AddFluxer,
    /// Open the account's menu, or close it when it's open; empty closes.
    Menu(String),
    LogOut(String),
    /// Open Add Account's step, and leave it for the accounts again.
    Add,
    /// Discord refused the active account's saved login: open the dialog
    /// on Add Account's step, where linking the same account again gives
    /// it the new login.
    Relink,
    Back,
    Close,
}

/// What the window keeps of the dialog: whether Add Account's step shows
/// and how many accounts were linked as it began, to tell another came.
#[derive(Debug, Default)]
pub struct Accounts {
    adding: bool,
    linked: usize,
    /// Add Account's step shows Fluxer's form, and how many Fluxer accounts
    /// there were as it began.
    #[cfg(feature = "fluxer")]
    fluxer: Option<usize>,
    /// The dialog was open at the last sync.
    shown: bool,
}

impl Accounts {
    /// Whether the linking steps show in place of the accounts: Add
    /// Account was pressed, or linking is under way.
    fn linking(&self, state: &AppState) -> bool {
        self.adding || state.discord_link.is_some()
    }

    /// Whether Fluxer's sign-in form shows in place of the accounts.
    fn adding_fluxer(&self) -> bool {
        #[cfg(feature = "fluxer")]
        return self.fluxer.is_some();
        #[cfg(not(feature = "fluxer"))]
        false
    }
}

pub fn update(app: &mut App, event: Event) -> Task<Message> {
    match event {
        Event::Switch(id) => app.client.dispatch(Action::SwitchDiscordAccount(id)),
        #[cfg(feature = "fluxer")]
        Event::SwitchFluxer(account) => {
            app.fluxer.update(crate::fluxer::Event::Show(account));
            app.fluxer_requests();
            app.client.dispatch(Action::CloseManageAccounts);
        }
        #[cfg(feature = "fluxer")]
        Event::LogOutFluxer(account) => {
            app.fluxer.update(crate::fluxer::Event::SignOut(account));
            app.fluxer_requests();
            app.client.dispatch(Action::OpenAccountMenu(String::new()));
        }
        #[cfg(feature = "fluxer")]
        Event::AddFluxer => {
            app.accounts.fluxer = Some(app.client.state().fluxer_accounts.len());
            return Task::batch([
                app.sync(),
                iced::widget::operation::focus(crate::fluxer::LOGIN),
            ]);
        }
        Event::Menu(id) => app.client.dispatch(Action::OpenAccountMenu(id)),
        Event::LogOut(id) => app.client.dispatch(Action::LogOutDiscordAccount(id)),
        Event::Add => {
            app.client.dispatch(Action::OpenAccountMenu(String::new()));
            app.accounts.adding = true;
            app.accounts.linked = app.client.state().discord_accounts.len();
        }
        Event::Relink => {
            app.client.dispatch(Action::OpenManageAccounts);
            let open = app.client.state().manage_accounts.is_some();
            let linked = app.client.state().discord_accounts.len();
            let accounts = &mut app.accounts;
            // Opened here, so the sync after leaves the step showing.
            if open && !accounts.shown {
                accounts.shown = true;
                accounts.adding = true;
                accounts.linked = linked;
                return Task::batch([
                    app.sync(),
                    iced::widget::operation::focus(crate::app::NOBODY),
                ]);
            }
        }
        Event::Back => back(app),
        Event::Close => {
            // Closing stops the linking, too.
            app.accounts.adding = false;
            #[cfg(feature = "fluxer")]
            {
                app.accounts.fluxer = None;
            }
            app.sign_in.drop_token();
            app.client.dispatch(Action::CloseManageAccounts);
            return Task::batch([app.sync(), crate::composer::refocus(app)]);
        }
    }
    app.sync()
}

/// Leaves Add Account's step: linking stops, and a token pasted goes.
fn back(app: &mut App) {
    app.accounts.adding = false;
    #[cfg(feature = "fluxer")]
    {
        app.accounts.fluxer = None;
    }
    app.sign_in.drop_token();
    app.client.dispatch(Action::CancelDiscordLink);
}

/// Escape: the account's menu first, then Add Account's step, then the
/// dialog.
pub fn escape(app: &mut App) -> Task<Message> {
    let state = app.client.state();
    let event = if state
        .manage_accounts
        .as_ref()
        .is_some_and(|dialog| dialog.menu.is_some())
    {
        Event::Menu(String::new())
    } else if app.accounts.linking(state) || app.accounts.adding_fluxer() {
        Event::Back
    } else {
        Event::Close
    };
    update(app, event)
}

/// Takes in the core's dialog: as it opens it takes the keys, and Add
/// Account's step ends once another account is linked, as it goes with
/// the dialog.
pub fn sync(app: &mut App) -> Task<Message> {
    let state = app.client.state();
    let open = state.manage_accounts.is_some();
    let linked = state.discord_accounts.len();
    let accounts = &mut app.accounts;
    if open != accounts.shown {
        accounts.shown = open;
        accounts.adding = false;
        #[cfg(feature = "fluxer")]
        {
            accounts.fluxer = None;
        }
        return if open {
            iced::widget::operation::focus(crate::app::NOBODY)
        } else {
            Task::none()
        };
    }
    if accounts.adding && linked > accounts.linked {
        accounts.adding = false;
        app.sign_in.drop_token();
    }
    // A Fluxer account signed in: back to the list, which shows it.
    #[cfg(feature = "fluxer")]
    if accounts
        .fluxer
        .is_some_and(|kept| state.fluxer_accounts.len() > kept)
    {
        accounts.fluxer = None;
    }
    Task::none()
}

/// The dialog over the dimmed window, while the core has it open.
pub fn view<'a>(accounts: &'a Accounts, cx: Ctx<'a>) -> Option<Element<'a, Message>> {
    let manage = cx.state.manage_accounts.as_ref()?;
    let theme = cx.look.theme;
    let fluxer = accounts.adding_fluxer();
    let linking = accounts.linking(cx.state) && !fluxer;
    let mut parts: Vec<Element<'a, Message>> = vec![
        cx.look.dialog_head(
            if linking || fluxer {
                "Add Account"
            } else {
                "Manage Accounts"
            },
            Message::Accounts(Event::Close),
        ),
        text(if fluxer {
            "Sign in to fluxer.com, or to a Fluxer instance you or a friend runs."
        } else if linking {
            "Logging in to another account will let you easily switch between accounts on this device."
        } else {
            "Switch accounts, sign in, sign out, go wild."
        })
        .size(14)
        .color(theme.secondary)
        .width(Length::Fill)
        .into(),
    ];
    if fluxer {
        #[cfg(feature = "fluxer")]
        parts.push(crate::fluxer::form(cx));
        parts.push(
            row![action(
                theme,
                "Back",
                Kind::Plain,
                Some(Message::Accounts(Event::Back))
            )]
            .into(),
        );
    } else if linking {
        parts.push(crate::signin::link_panel(cx));
        parts.push(
            row![action(
                theme,
                "Back",
                Kind::Plain,
                Some(Message::Accounts(Event::Back))
            )]
            .into(),
        );
    } else {
        let mut list = column![].spacing(8).width(Length::Fill);
        for account in &cx.state.discord_accounts {
            let menu = manage.menu.as_deref() == Some(account.id.as_str());
            let card = Card {
                label: account.label(),
                detail: None,
                avatar: account.avatar.as_deref(),
                active: account.id == cx.state.discord_active,
                menu_key: account.id.clone(),
                switch: Event::Switch(account.id.clone()),
                log_out: Event::LogOut(account.id.clone()),
            };
            list = list.push(card.view(cx, menu));
        }
        #[cfg(feature = "fluxer")]
        for (account, origin, name) in &cx.state.fluxer_accounts {
            let key = format!("fluxer:{account}");
            let menu = manage.menu.as_deref() == Some(key.as_str());
            let host = origin
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .trim_end_matches('/');
            let card = Card {
                label: name,
                detail: Some(format!("{host} · Fluxer")),
                avatar: None,
                active: cx.state.fluxer_shown == Some(*account),
                menu_key: key,
                switch: Event::SwitchFluxer(*account),
                log_out: Event::LogOutFluxer(*account),
            };
            list = list.push(card.view(cx, menu));
        }
        parts.push(list.into());
        parts.push(
            action(
                theme,
                ADD_DISCORD,
                Kind::Plain,
                Some(Message::Accounts(Event::Add)),
            )
            .wide(40.0)
            .into(),
        );
        #[cfg(feature = "fluxer")]
        parts.push(
            action(
                theme,
                "Add a Fluxer account",
                Kind::Plain,
                Some(Message::Accounts(Event::AddFluxer)),
            )
            .wide(40.0)
            .into(),
        );
    }
    let width = WIDTH.min(cx.look.window.width - 48.0);
    Some(
        cx.look
            .framed(parts, width, Message::Accounts(Event::Close)),
    )
}

/// One account as the dialog lists it.
struct Card<'a> {
    label: &'a str,
    /// What network and server it's on, for a Fluxer account.
    detail: Option<String>,
    avatar: Option<&'a str>,
    active: bool,
    /// What `Event::Menu` names it by.
    menu_key: String,
    switch: Event,
    log_out: Event,
}

impl<'a> Card<'a> {
    /// Its picture and name, "Active account" under the one in use, Switch
    /// on the others, and the button for its menu, which opens under it.
    fn view(self, cx: Ctx<'a>, menu: bool) -> Element<'a, Message> {
        let theme = cx.look.theme;
        let mut names = column![
            crate::elide::elide(self.label)
                .size(16)
                .font(BOLD)
                .color(theme.text)
        ]
        .width(Length::Fill);
        if let Some(detail) = self.detail {
            names = names.push(text(detail).size(13).color(theme.secondary));
        }
        if self.active {
            names = names.push(
                text("Active account")
                    .size(13)
                    .font(SEMIBOLD)
                    .color(theme.live),
            );
        }
        let more = cx
            .look
            .icon_button(
                Icon::Ellipsis,
                format!("More options for {}", self.label),
                Message::Accounts(Event::Menu(self.menu_key)),
            )
            .size(32.0, 20);
        let mut parts = row![cx.avatar(self.avatar, self.label, 40.0, 20.0, 1.0), names]
            .spacing(8)
            .align_y(Alignment::Center);
        if !self.active {
            parts = parts.push(
                action(
                    theme,
                    "Switch",
                    Kind::Plain,
                    Some(Message::Accounts(self.switch)),
                )
                .small(),
            );
        }
        let ground = theme.active;
        let line = container(parts.push(more))
            .padding(Padding {
                left: 16.0,
                right: 12.0,
                ..Padding::ZERO
            })
            .height(CARD)
            .width(Length::Fill)
            .align_y(Alignment::Center)
            .style(move |_| rounded(ground, 8));
        if !menu {
            return line.into();
        }
        let rows = column![cx.look.menu_item(
            item("Log out", Icon::LogOut, true),
            Light::Pointer,
            Message::Accounts(self.log_out),
        )]
        .spacing(2)
        .width(MENU);
        let panel = container(rows)
            .padding(8)
            .style(controls::menu_panel(theme));
        column![
            line,
            container(panel).width(Length::Fill).align_x(Alignment::End)
        ]
        .spacing(4)
        .into()
    }
}

/// A row of the account's menu.
fn item(label: &'static str, icon: Icon, danger: bool) -> Item<'static> {
    Item {
        label: label.into(),
        icon: Some(icon),
        danger,
        slot: true,
        disabled: false,
        subtitle: None,
        check: Check::None,
    }
}
