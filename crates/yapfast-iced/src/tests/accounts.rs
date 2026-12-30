//! Switch Accounts in the account's popover and Manage Accounts: choosing
//! the account in use, logging one out, and linking another beside them.

use iced::keyboard::{Key, key};
use yapfast_core::chat::{Command, DiscordAccount, DiscordCommand, Event};

use super::{change, interact, preview, shows};
use crate::{
    accounts::Event as AccountsEvent,
    app::{App, Message},
    status::Event as StatusEvent,
};

fn account(id: &str, name: &str) -> DiscordAccount {
    DiscordAccount {
        needs_login: false,
        id: id.into(),
        username: name.into(),
        name: name.into(),
        avatar: None,
    }
}

/// Two accounts linked, the first in use.
fn two(app: &mut App) {
    change(app, |state| state.discord_user = Some("1".into()));
    app.client.apply(Event::DiscordAccounts {
        accounts: vec![account("1", "alex_main"), account("2", "alex_alt")],
        active: "1".into(),
    });
    let _ = app.sync();
}

fn escape(app: &mut App) {
    let _ = app.update(Message::Key(
        Key::Named(key::Named::Escape),
        Default::default(),
    ));
}

/// What the core sent its backend about accounts.
fn sent(app: &App) -> Vec<DiscordCommand> {
    app.client
        .sent
        .iter()
        .filter_map(|command| match command {
            Command::Discord(
                command @ (DiscordCommand::SwitchAccount(_) | DiscordCommand::RemoveAccount(_)),
            ) => Some(command.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn switch_accounts_lists_the_accounts_and_switches_to_one() {
    let (mut app, _folder) = preview();
    let _ = app.update(Message::Status(StatusEvent::Toggle));
    assert!(!shows(&app, "Switch Accounts"), "none linked");
    two(&mut app);
    assert!(shows(&app, "Switch Accounts"));
    assert!(!shows(&app, "Manage Accounts"), "the list is closed");
    // The pointer on the row opens the list beside the card.
    let _ = app.update(Message::Status(StatusEvent::Accounts));
    assert!(shows(&app, "alex_main") && shows(&app, "alex_alt"));
    assert!(shows(&app, "Manage Accounts"));
    // Leaving the row toward the flyout keeps it open once the flyout is entered;
    // leaving the flyout without touching another row closes it when the delay elapses.
    let _ = app.update(Message::Status(StatusEvent::AccountsRowExit));
    assert!(
        shows(&app, "Manage Accounts"),
        "stays open during gap grace delay"
    );
    let _ = app.update(Message::Status(StatusEvent::AccountsFlyout(true)));
    let _ = app.update(Message::Status(StatusEvent::AccountsLeaveDue(2)));
    assert!(shows(&app, "Manage Accounts"), "stale exit timer ignored");
    let _ = app.update(Message::Status(StatusEvent::AccountsFlyout(false)));
    assert!(
        shows(&app, "Manage Accounts"),
        "still open until grace delay elapses"
    );
    let _ = app.update(Message::Status(StatusEvent::AccountsLeaveDue(4)));
    assert!(
        !shows(&app, "Manage Accounts"),
        "closes after leaving flyout"
    );
    // Moving the pointer to another row closes the Switch Accounts flyout immediately.
    let _ = app.update(Message::Status(StatusEvent::Accounts));
    assert!(shows(&app, "Manage Accounts"));
    let _ = app.update(Message::Status(StatusEvent::HideAccounts));
    assert!(
        !shows(&app, "Manage Accounts"),
        "flyout closed on hover away"
    );
    // Reopening and expanding status also closes the Switch Accounts flyout.
    let _ = app.update(Message::Status(StatusEvent::Accounts));
    assert!(shows(&app, "Manage Accounts"));
    let _ = app.update(Message::Status(StatusEvent::Expand));
    assert!(
        !shows(&app, "Manage Accounts"),
        "flyout closed when expanding status"
    );
    let _ = app.update(Message::Status(StatusEvent::Accounts));
    interact(&mut app, |ui| {
        ui.click("alex_alt").expect("the other account");
    });
    assert!(app.status.popover.is_none(), "the popover goes");
    assert!(matches!(sent(&app).as_slice(), [DiscordCommand::SwitchAccount(id)] if id == "2"));
}

#[test]
fn old_switch_accounts_timer_cannot_close_a_reopened_popover() {
    let (mut app, _folder) = preview();
    two(&mut app);

    let _ = app.update(Message::Status(StatusEvent::Toggle));
    let _ = app.update(Message::Status(StatusEvent::Accounts));
    let _ = app.update(Message::Status(StatusEvent::AccountsRowExit));
    // The timer is pending when the first popover closes.
    let _ = app.update(Message::Status(StatusEvent::Close));

    let _ = app.update(Message::Status(StatusEvent::Toggle));
    let _ = app.update(Message::Status(StatusEvent::Accounts));
    let _ = app.update(Message::Status(StatusEvent::AccountsRowExit));
    assert!(shows(&app, "Manage Accounts"));

    let _ = app.update(Message::Status(StatusEvent::AccountsLeaveDue(2)));
    assert!(
        shows(&app, "Manage Accounts"),
        "the old popover's timer must not shorten the new flyout's grace period"
    );
    let _ = app.update(Message::Status(StatusEvent::AccountsLeaveDue(4)));
    assert!(
        !shows(&app, "Manage Accounts"),
        "the new flyout closes on its own timer"
    );
}

#[test]
fn the_pointer_can_rest_between_switch_accounts_and_its_list() {
    let (mut app, _folder) = preview();
    two(&mut app);
    let _ = app.update(Message::Status(StatusEvent::Toggle));
    let _ = app.update(Message::Status(StatusEvent::Accounts));
    // Past the row's end, still over the card's padding.
    interact(&mut app, |ui| {
        let row = ui.find("Switch Accounts").expect("the row");
        let row = row.visible_bounds().expect("in view");
        let at = iced::Point::new(crate::account::INSET + 288.0, row.center_y());
        ui.point_at(at);
        ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: at,
        })]);
    });
    let _ = app.update(Message::Status(StatusEvent::AccountsRowExit));
    for seq in 0..10 {
        let _ = app.update(Message::Status(StatusEvent::AccountsLeaveDue(seq)));
    }
    assert!(shows(&app, "Manage Accounts"));
}

/// The Switch Accounts list lines its top up with its row, with the
/// account's frame and effect around and over the card.
#[test]
fn switch_accounts_list_stays_level_with_its_row_with_cosmetics() {
    use std::sync::Arc;
    use yapfast_core::chat::{
        EffectLayer, Picture, Pixels, Profile, ProfileEffect, ProfileFrameLayer,
    };
    let (mut app, _folder) = preview();
    let solid = Arc::new(Picture {
        width: 4,
        height: 4,
        rgba: Pixels::new(4, 4, vec![200; 64]),
        animation: None,
    });
    two(&mut app);
    change(&mut app, |state| {
        state.pictures.insert("frame-art".into(), solid.clone());
        state
            .pictures
            .insert("effect-art#effect".into(), solid.clone());
        state.profile_effects.push(Arc::new(ProfileEffect {
            sku: "9".into(),
            still: Some("effect-art#effect".into()),
            layers: vec![EffectLayer {
                src: "effect-layer#effect".into(),
                x: 0,
                y: 0,
                start: 0,
                duration: 1000,
                looped: false,
                loop_delay: 0,
            }],
        }));
        state.account_profile = Some(Arc::new(Profile {
            id: "1".into(),
            effect: Some("9".into()),
            frame: Arc::from([ProfileFrameLayer {
                src: "frame-art".into(),
                kind: "staple".into(),
                anchor: "top".into(),
                front: true,
            }]),
            ..Default::default()
        }));
    });
    let _ = app.update(Message::Status(StatusEvent::Toggle));
    let _ = app.update(Message::Status(StatusEvent::Accounts));
    let mut ui =
        iced_test::Simulator::with_size(iced::Settings::default(), app.shell.frame, app.view());
    let bounds = |ui: &mut iced_test::Simulator<'_, Message>, text: &str| {
        let mut found = None;
        let _ = ui.find(|candidate: iced_test::selector::Candidate<'_>| {
            if let iced_test::selector::Candidate::Text {
                content,
                visible_bounds: Some(bounds),
                ..
            } = candidate
                && content == text
            {
                found = Some(bounds);
            }
            None::<()>
        });
        found.unwrap_or_else(|| panic!("{text:?} isn't in view"))
    };
    let row = bounds(&mut ui, "Switch Accounts");
    let first = bounds(&mut ui, "alex_main");
    // The list's top is the row's; its 8 px padding and 40 px rows put the
    // first account's text 8 px below the row's.
    let offset = first.center_y() - row.center_y();
    assert!(
        (offset - 8.0).abs() <= 1.5,
        "the list is level with its row, not {offset} px off"
    );
    assert!(first.x > row.x + 100.0, "and beside the card");
}

#[test]
fn pressing_switch_accounts_opens_manage_accounts() {
    let (mut app, _folder) = preview();
    two(&mut app);
    let _ = app.update(Message::Status(StatusEvent::Toggle));
    interact(&mut app, |ui| {
        ui.click("Switch Accounts").expect("Switch Accounts");
    });
    assert!(app.status.popover.is_none(), "the popover goes");
    assert!(app.client.state().manage_accounts.is_some());
}

#[test]
fn manage_accounts_opens_from_the_list_and_logs_an_account_out() {
    let (mut app, _folder) = preview();
    two(&mut app);
    let _ = app.update(Message::Status(StatusEvent::Toggle));
    let _ = app.update(Message::Status(StatusEvent::Accounts));
    interact(&mut app, |ui| {
        ui.click("Manage Accounts").expect("Manage Accounts");
    });
    assert!(app.status.popover.is_none(), "the popover goes");
    assert!(app.client.state().manage_accounts.is_some());
    assert!(shows(&app, "Manage Accounts") && shows(&app, "Add an account"));
    assert!(shows(&app, "Switch accounts, sign in, sign out, go wild."));
    assert!(shows(&app, "Active account"), "the one in use says so");
    // Switch on the other account only, and a menu with Log out alone.
    let _ = app.update(Message::Accounts(AccountsEvent::Menu("1".into())));
    assert!(shows(&app, "Log out") && !shows(&app, "Switch Account"));
    escape(&mut app);
    assert!(!shows(&app, "Log out"));
    assert!(app.client.state().manage_accounts.is_some());
    interact(&mut app, |ui| {
        ui.click("Switch").expect("Switch on the other account");
    });
    assert!(matches!(sent(&app).as_slice(), [DiscordCommand::SwitchAccount(id)] if id == "2"));
    let _ = app.update(Message::Accounts(AccountsEvent::Menu("2".into())));
    interact(&mut app, |ui| {
        ui.click("Log out").expect("Log out");
    });
    assert!(matches!(
        sent(&app).as_slice(),
        [DiscordCommand::SwitchAccount(_), DiscordCommand::RemoveAccount(id)] if id == "2"
    ));
    assert!(!shows(&app, "Log out"), "the menu closes");
    escape(&mut app);
    assert!(app.client.state().manage_accounts.is_none());
    assert!(!shows(&app, "Manage Accounts"));
}

#[test]
#[cfg(not(feature = "matrix"))]
fn a_rejected_login_offers_to_link_again_instead_of_switching() {
    let (mut app, _folder) = preview();
    two(&mut app);
    app.client.app.state.discord_accounts[1].needs_login = true;
    app.client
        .dispatch(yapfast_core::application::Action::OpenManageAccounts);
    let _ = app.sync();
    assert!(!shows(&app, "Switch"));
    interact(&mut app, |ui| {
        ui.click("Link again").expect("relink rejected login");
    });
    assert!(shows(&app, "Show the code"));
    assert!(shows(&app, "Link your Discord account with your phone."));
    assert!(shows(&app, "Use a token"));
}

#[test]
#[cfg(not(feature = "matrix"))]
fn add_account_links_another_in_the_dialog_and_back_leaves_it() {
    use yapfast_core::discord_link::Progress;
    let folder = tempfile::tempdir_in(super::local()).expect("test folder");
    let mut app = super::start(&folder, false);
    app.client.app.state.account = Some("1".into());
    app.client.app.state.discord_linked = true;
    two(&mut app);
    app.client
        .dispatch(yapfast_core::application::Action::OpenManageAccounts);
    let _ = app.sync();
    assert!(shows(&app, "Manage Accounts"));
    interact(&mut app, |ui| {
        ui.click("Add an account").expect("Add an account");
    });
    // The linking steps take the dialog's place.
    assert!(shows(&app, "Add Account"));
    assert!(shows(
        &app,
        "Logging in to another account will let you easily switch between accounts on this device."
    ));
    assert!(shows(&app, "Show the code") && shows(&app, "Back"));
    assert!(!shows(&app, "alex_main"));
    // A code shows as it does on the sign-in screen, though an account is in
    // use, and a token pasted stays to fix.
    let _ = app.update(Message::SignIn(crate::signin::Event::OpenToken));
    assert!(shows(
        &app,
        "Sign in at discord.com in your browser. Open Developer Tools, \
         choose Network and reload the page. Select a /users/@me request \
         and copy the Authorization value from Request Headers."
    ));
    let _ = app.update(Message::SignIn(crate::signin::Event::Token(
        "a-token".into(),
    )));
    app.client.app.state.discord_link = Some(yapfast_core::application::DiscordLink::Starting);
    let _ = app.sync();
    let _ = app.update(Message::Linking(Progress::Code(
        "https://discord.com/ra/a-code".into(),
    )));
    assert!(app.sign_in.code.is_some(), "the QR code drawn");
    assert!(shows(&app, "Scan it with the Discord app"));
    assert_eq!(app.sign_in.token, "a-token");
    // Back stops the linking, forgets the token and lists the accounts.
    interact(&mut app, |ui| {
        ui.click("Back").expect("Back");
    });
    assert!(app.client.state().discord_link.is_none());
    assert!(app.sign_in.token.is_empty() && !app.sign_in.token_open);
    assert!(app.sign_in.code.is_none(), "the code let go");
    assert!(shows(&app, "alex_main") && shows(&app, "Add an account"));
    assert!(app.client.state().manage_accounts.is_some());
    // Escape in the step goes back first, then closes.
    let _ = app.update(Message::Accounts(AccountsEvent::Add));
    assert!(shows(&app, "Show the code"));
    escape(&mut app);
    assert!(shows(&app, "alex_main"), "back to the accounts");
    escape(&mut app);
    assert!(app.client.state().manage_accounts.is_none());
}

#[test]
fn switching_account_closes_manage_accounts() {
    let (mut app, _folder) = preview();
    two(&mut app);
    app.client
        .dispatch(yapfast_core::application::Action::OpenManageAccounts);
    let _ = app.sync();
    assert!(shows(&app, "Manage Accounts"));
    app.client.apply(Event::DiscordSwitched);
    let _ = app.sync();
    assert!(!shows(&app, "Manage Accounts"));
}
