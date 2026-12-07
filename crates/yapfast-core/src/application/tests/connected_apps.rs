use super::*;
use crate::chat::{AuthorizedApp, ConnectedApps, DiscordCommand, LinkedAccount};
use yapfast_discord::service::{Snapshot, Status};

fn spotify() -> LinkedAccount {
    LinkedAccount {
        id: "sp1".into(),
        kind: "spotify".into(),
        name: "Matttt".into(),
        verified: true,
        has_activity: true,
        ..Default::default()
    }
}

fn bloxlink() -> AuthorizedApp {
    AuthorizedApp {
        id: "tok1".into(),
        name: "Bloxlink".into(),
        permissions: vec!["Access your username, avatar, and banner".into()],
        ..Default::default()
    }
}

fn loaded() -> Application {
    let mut app = Application::default();
    let effects = app.dispatch(Action::LoadConnectedApps);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::LoadConnectedApps
        ))]
    ));
    assert!(app.state.connected_apps.loading);
    // Opening the page again while it loads asks nothing more.
    assert!(app.dispatch(Action::LoadConnectedApps).is_empty());
    app.apply(Event::ConnectedAppsLoaded(Ok(ConnectedApps {
        accounts: vec![spotify()],
        apps: vec![bloxlink()],
    })));
    app
}

fn backend(effects: &[Effect]) -> Vec<&DiscordCommand> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Backend(Command::Discord(command)) => Some(command),
            _ => None,
        })
        .collect()
}

#[test]
fn lists_linked_accounts_and_authorized_apps() {
    let app = loaded();
    let page = &app.state.connected_apps;
    assert!(!page.loading && page.opened && page.error.is_none());
    assert_eq!(page.accounts, vec![spotify()]);
    assert_eq!(page.apps, vec![bloxlink()]);
}

#[test]
fn a_switch_moves_at_once_and_back_if_discord_refuses() {
    let mut app = loaded();
    let effects = app.dispatch(Action::SetLinkedAccount {
        kind: "spotify".into(),
        id: "sp1".into(),
        on_profile: Some(true),
        show_activity: None,
    });
    assert!(matches!(
        backend(&effects).as_slice(),
        [DiscordCommand::SetLinkedAccount {
            on_profile: Some(true),
            show_activity: None,
            ..
        }]
    ));
    let page = &app.state.connected_apps;
    assert!(page.accounts[0].on_profile);
    assert!(page.busy.contains("spotify/sp1"));

    // Refused: the list loads again, to show what Discord has.
    let effects = app.apply(Event::LinkedAccountChanged {
        kind: "spotify".into(),
        id: "sp1".into(),
        result: Err("no".into()),
    });
    assert!(matches!(
        backend(&effects).as_slice(),
        [DiscordCommand::LoadConnectedApps]
    ));
    let page = &app.state.connected_apps;
    assert!(page.busy.is_empty());
    assert_eq!(page.error.as_deref(), Some("no"));

    // Accepted: the account is as Discord answered.
    app.apply(Event::ConnectedAppsLoaded(Ok(ConnectedApps {
        accounts: vec![spotify()],
        apps: vec![],
    })));
    app.dispatch(Action::SetLinkedAccount {
        kind: "spotify".into(),
        id: "sp1".into(),
        on_profile: None,
        show_activity: Some(true),
    });
    let answered = LinkedAccount {
        show_activity: true,
        ..spotify()
    };
    let effects = app.apply(Event::LinkedAccountChanged {
        kind: "spotify".into(),
        id: "sp1".into(),
        result: Ok(Some(answered.clone())),
    });
    assert!(effects.is_empty());
    assert_eq!(app.state.connected_apps.accounts, vec![answered]);
}

#[test]
fn removes_an_account_and_deauthorizes_an_app_once_each() {
    let mut app = loaded();
    let remove = || Action::RemoveLinkedAccount {
        kind: "spotify".into(),
        id: "sp1".into(),
    };
    assert_eq!(backend(&app.dispatch(remove())).len(), 1);
    // A second click while Discord works asks nothing more.
    assert!(app.dispatch(remove()).is_empty());
    app.apply(Event::LinkedAccountChanged {
        kind: "spotify".into(),
        id: "sp1".into(),
        result: Ok(None),
    });
    assert!(app.state.connected_apps.accounts.is_empty());

    assert!(matches!(
        backend(&app.dispatch(Action::Deauthorize("tok1".into()))).as_slice(),
        [DiscordCommand::Deauthorize { id }] if id == "tok1"
    ));
    assert!(app.dispatch(Action::Deauthorize("tok1".into())).is_empty());
    app.apply(Event::Deauthorized {
        id: "tok1".into(),
        result: Ok(()),
    });
    let page = &app.state.connected_apps;
    assert!(page.apps.is_empty() && page.busy.is_empty());
}

#[test]
fn linking_opens_discords_sign_in_page_and_waits_for_the_account() {
    let mut app = loaded();
    let effects = app.dispatch(Action::LinkAccount("steam".into()));
    assert!(matches!(
        backend(&effects).as_slice(),
        [DiscordCommand::LinkAccount { kind }] if kind == "steam"
    ));
    // One at a time.
    assert!(
        app.dispatch(Action::LinkAccount("github".into()))
            .is_empty()
    );
    let effects = app.apply(Event::LinkAccountAt {
        kind: "steam".into(),
        result: Ok("https://steamcommunity.com/openid/login".into()),
    });
    assert!(matches!(
        effects.as_slice(),
        [Effect::OpenPage(url)] if url == "https://steamcommunity.com/openid/login"
    ));
    let page = &app.state.connected_apps;
    assert_eq!(page.linking, None);
    assert_eq!(page.linked_in_browser.as_deref(), Some("steam"));

    // Discord says the links changed: the open page lists them again, and
    // the note goes once the account is there.
    let effects = app.apply(Event::Discord(Arc::new(Snapshot {
        status: Status::Online,
        connections_changed: 1,
        ..Default::default()
    })));
    assert!(
        backend(&effects)
            .iter()
            .any(|command| matches!(command, DiscordCommand::LoadConnectedApps))
    );
    let steam = LinkedAccount {
        id: "st1".into(),
        kind: "steam".into(),
        name: "matt".into(),
        ..Default::default()
    };
    app.apply(Event::ConnectedAppsLoaded(Ok(ConnectedApps {
        accounts: vec![spotify(), steam],
        apps: vec![],
    })));
    assert_eq!(app.state.connected_apps.linked_in_browser, None);
}

#[test]
fn a_closed_page_loads_nothing_when_the_links_change() {
    let mut app = Application::default();
    let effects = app.apply(Event::Discord(Arc::new(Snapshot {
        status: Status::Online,
        connections_changed: 3,
        ..Default::default()
    })));
    assert!(
        !backend(&effects)
            .iter()
            .any(|command| matches!(command, DiscordCommand::LoadConnectedApps))
    );
}
