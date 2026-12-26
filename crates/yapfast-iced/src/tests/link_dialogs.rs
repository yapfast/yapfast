//! The dialogs a clicked event, gift or authorization link opens: what
//! each says is the core's prompt, and its buttons go to the core.

use iced::{Point, keyboard::key};
use yapfast_core::{
    application::{EventDialog, GiftDialog, OAuthDialog},
    chat::{EventPreview, GiftPreview, OAuthGuild, OAuthPreview},
};

use super::{change, interact, server::discord_server, shows};
use crate::app::{App, Message};

fn press(app: &mut App, named: key::Named) {
    let _ = app.update(Message::Key(
        iced::keyboard::Key::Named(named),
        Default::default(),
    ));
}

/// The dialog of the app's request numbered `request`, looked up.
fn apps_request(request: u64) -> OAuthDialog {
    OAuthDialog {
        query: Some("q".into()),
        app: Some(request),
        preview: Some(OAuthPreview {
            query: "q".into(),
            name: "Alien App".into(),
            about: None,
            icon: None,
            bot: None,
            wants: vec!["Interface with your Discord client"],
            permissions: None,
            controls_client: true,
            authorized: true,
            redirect: None,
            guild_install: false,
            guild_locked: false,
            wanted_guild: None,
            guilds: vec![],
        }),
        ..Default::default()
    }
}

fn authorizing(app: &App) -> bool {
    app.client.state().oauth.as_ref().unwrap().authorizing
}

fn click_authorize(app: &mut App) {
    interact(app, |ui| {
        ui.click("Authorize").expect("the button");
    });
}

/// Moves the shown request's clock a second back, as if it waited.
fn wait_a_second(app: &mut App) {
    let (_, shown) = app.link_dialogs.offered.as_mut().expect("its clock runs");
    *shown = shown
        .checked_sub(std::time::Duration::from_secs(1))
        .expect("a second ago");
}

/// An app over RPC opens the dialog by itself, so a click meant for what was
/// there doesn't authorize it.
#[test]
fn an_apps_request_takes_no_click_as_it_opens() {
    use crate::link_dialogs::Event;
    let (mut app, _folder) = discord_server(0, |_, _| {});
    change(&mut app, |state| {
        state.preview = false;
        state.oauth = Some(apps_request(1));
    });
    assert!(shows(&app, "Authorize Alien App"));
    click_authorize(&mut app);
    let _ = app.update(Message::LinkDialog(Event::Authorize));
    assert!(!authorizing(&app));
    wait_a_second(&mut app);
    click_authorize(&mut app);
    assert!(authorizing(&app));
    // The next one waits again.
    change(&mut app, |state| state.oauth = None);
    assert!(app.link_dialogs.offered.is_none());
}

/// Each app's request waits its own second, also when it takes the place of
/// another's at once, or opens over a gift after another's closed.
#[test]
fn each_apps_request_waits_its_own_second() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    change(&mut app, |state| {
        state.preview = false;
        state.oauth = Some(apps_request(1));
    });
    wait_a_second(&mut app);
    change(&mut app, |state| state.oauth = Some(apps_request(2)));
    click_authorize(&mut app);
    assert!(!authorizing(&app), "the second's own clock");
    wait_a_second(&mut app);
    click_authorize(&mut app);
    assert!(authorizing(&app));
    change(&mut app, |state| {
        state.gift = Some(GiftDialog {
            code: "2CG6SV9QtRxerJTgCYNDnU7M".into(),
            ..Default::default()
        });
        state.oauth = Some(apps_request(3));
    });
    wait_a_second(&mut app);
    change(&mut app, |state| state.oauth = None);
    assert!(app.client.state().gift.is_some());
    change(&mut app, |state| state.oauth = Some(apps_request(4)));
    click_authorize(&mut app);
    assert!(!authorizing(&app), "not ready over the gift");
}

#[test]
fn authorizing_an_app_says_what_it_asks_for_and_where_it_goes() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    // A plain bot link is the dialog's, not the browser's.
    let _ = crate::links::follow_link(
        &mut app,
        "https://discord.com/oauth2/authorize?client_id=157730590492196864&scope=bot",
        Point::new(400.0, 300.0),
    );
    assert!(app.client.state().oauth.is_some());
    assert!(shows(&app, "Looking up the application..."));
    let guild = |id: &str, name: &str, can_add| OAuthGuild {
        id: id.into(),
        name: name.into(),
        icon: None,
        can_add,
    };
    let preview = OAuthPreview {
        query: "q".into(),
        name: "Alien App".into(),
        about: None,
        icon: None,
        bot: Some("Alien App".into()),
        wants: vec![
            "Add a bot to a server",
            "Interface with your Discord client",
        ],
        // Administrator, View Channels, and bit 60, which no switch shows.
        permissions: Some((1 << 3) | (1 << 10) | (1 << 60)),
        controls_client: true,
        authorized: false,
        redirect: None,
        guild_install: true,
        guild_locked: true,
        wanted_guild: Some("20".into()),
        guilds: vec![guild("10", "Server", true), guild("20", "Builders", true)],
    };
    change(&mut app, |state| {
        state.oauth = Some(OAuthDialog {
            query: Some("q".into()),
            preview: Some(preview.clone()),
            guild: Some("20".into()),
            ..Default::default()
        });
    });
    let prompt = app.client.state().oauth_prompt().expect("open");
    assert!(prompt.warning.contains("control your Discord client"));
    assert!(prompt.warning.contains("Administrator"));
    assert!(
        prompt.wants.contains("and 1 more permission"),
        "{}",
        prompt.wants
    );
    for words in [
        "Authorize Alien App",
        "ADD TO SERVER",
        // The one server the link names shows, and no picker.
        "Builders",
        "Authorize",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(shows(&app, &prompt.warning));
    assert!(!prompt.guild_picker);
    // In a short window it stays inside it, its foot a scroll away.
    let frame = app.shell.frame;
    app.shell.frame = iced::Size::new(800.0, 200.0);
    app.window = app.shell.frame;
    interact(&mut app, |ui| {
        let head = ui.find("Authorize Alien App").expect("the head");
        let head = head.visible_bounds().expect("in view");
        assert!(head.y >= 0.0, "{head:?}");
        ui.point_at(head.center());
        ui.simulate(crate::widgets::swipe(-2000.0));
        let foot = ui.find("Authorize").expect("the foot");
        let foot = foot.visible_bounds().expect("scrolled into view");
        assert!(foot.y + foot.height <= 200.0, "{foot:?}");
    });
    app.shell.frame = frame;
    app.window = frame;
    // One that may go to any of them offers them.
    change(&mut app, |state| {
        let dialog = state.oauth.as_mut().expect("open");
        dialog.preview.as_mut().expect("found").guild_locked = false;
        dialog.guild = Some("10".into());
    });
    assert!(shows(&app, "Server"));
    // A click on the dim closes the open list, and only the list.
    let _ = app.update(Message::LinkDialog(crate::link_dialogs::Event::GuildMenu));
    assert!(app.link_dialogs.guild_menu);
    interact(&mut app, |ui| {
        ui.point_at(Point::new(10.0, 10.0));
        ui.simulate(iced_test::simulator::click());
    });
    assert!(!app.link_dialogs.guild_menu, "the list closed");
    assert!(app.client.state().oauth.is_some(), "the dialog stays");
    let _ = app.update(Message::LinkDialog(crate::link_dialogs::Event::Guild(1)));
    assert_eq!(
        app.client
            .state()
            .oauth
            .as_ref()
            .and_then(|dialog| dialog.guild.clone()),
        Some("20".into()),
        "the second server is chosen"
    );
    // An address that isn't a web page waits to be copied.
    change(&mut app, |state| {
        state.oauth = Some(OAuthDialog {
            query: Some("q".into()),
            done: true,
            next: Some("myapp://cb?code=x".into()),
            ..Default::default()
        });
    });
    assert!(shows(&app, "myapp://cb?code=x") && shows(&app, "Copy"));
    assert!(!shows(&app, "Cancel"), "Close alone, once authorized");
    press(&mut app, key::Named::Escape);
    assert!(app.client.state().oauth.is_none());
}

#[test]
fn a_gift_shows_what_it_grants_and_redeems_on_the_click() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    let _ = crate::links::follow_link(
        &mut app,
        "https://discord.gift/2CG6SV9QtRxerJTgCYNDnU7M",
        Point::new(400.0, 300.0),
    );
    assert!(
        app.client.state().gift.is_some(),
        "the dialog, not the browser"
    );
    assert!(shows(&app, "You've been sent a gift"));
    change(&mut app, |state| {
        state.gift = Some(GiftDialog {
            code: "2CG6SV9QtRxerJTgCYNDnU7M".into(),
            preview: Some(GiftPreview {
                name: "Nitro".into(),
                plan: Some("Nitro Monthly".into()),
                gifter: Some("Gift Giver".into()),
                redeemed: false,
                spent: false,
                in_discord: false,
            }),
            ..Default::default()
        });
    });
    for words in ["Nitro", "Nitro Monthly · from Gift Giver", "Redeem Gift"] {
        assert!(shows(&app, words), "{words}");
    }
    interact(&mut app, |ui| {
        ui.click("Redeem Gift").expect("Redeem Gift");
    });
    assert!(!app.client.state().redeeming_gifts.is_empty(), "redeeming");
    assert!(shows(&app, "Redeeming..."));
    press(&mut app, key::Named::Escape);
    assert!(app.client.state().gift.is_none());
}

#[test]
fn an_event_shows_when_and_where_and_marks_interest() {
    let (mut app, _folder) = discord_server(0, |_, _| {});
    change(&mut app, |state| {
        state.scheduled_event = Some(EventDialog {
            event: Some("5".into()),
            preview: Some(EventPreview {
                event: "5".into(),
                guild: "10".into(),
                name: "Game night".into(),
                description: Some("Bring snacks.".into()),
                starts_at: 0,
                ends_at: None,
                room: None,
                location: Some("The lounge".into()),
                creator: Some("Riley".into()),
                interested_count: Some(3),
                active: false,
                over: false,
                interested: false,
            }),
            ..Default::default()
        });
    });
    for words in [
        "Event",
        "Game night",
        "The lounge · by Riley · 3 interested",
        "Bring snacks.",
        "Interested",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    interact(&mut app, |ui| {
        ui.click("Interested").expect("Interested");
    });
    let dialog = app.client.state().scheduled_event.clone().expect("open");
    assert!(dialog.marking || dialog.error.is_some(), "{dialog:?}");
    press(&mut app, key::Named::Escape);
    assert!(app.client.state().scheduled_event.is_none());
}

/// A link's confirmation shows in the stock look, whatever the theme: no
/// theme's colours, art or overlays over "This link goes to …". Closing
/// it shows the theme again.
#[test]
fn link_confirmations_show_the_whole_window_in_the_stock_look() {
    let (mut app, _folder) = super::preview();
    assert!(app.choose_theme("nord"));
    let stock = crate::themes::stock_theme();

    app.leaving = Some("https://example.com/away".into());
    let _ = app.update(Message::Nothing);
    assert_eq!(app.theme.id, stock.id, "leaving");
    assert_eq!(app.theme.chat, stock.chat);
    app.leaving = None;
    let _ = app.update(Message::Nothing);
    assert_eq!(app.theme.id, "nord");

    change(&mut app, |state| state.oauth = Some(OAuthDialog::default()));
    let _ = app.update(Message::Nothing);
    assert_eq!(app.theme.id, stock.id, "authorizing");
    change(&mut app, |state| state.oauth = None);
    let _ = app.update(Message::Nothing);
    assert_eq!(app.theme.id, "nord");

    change(&mut app, |state| state.gift = Some(GiftDialog::default()));
    let _ = app.update(Message::Nothing);
    assert_eq!(app.theme.id, stock.id, "a gift");
    change(&mut app, |state| state.gift = None);
    let _ = app.update(Message::Nothing);
    assert_eq!(app.theme.id, "nord");
}
