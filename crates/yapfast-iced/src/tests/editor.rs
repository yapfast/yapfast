//! The profile editor: the card shows what's written, a text clicked turns
//! into its field, Discord's bar offers to save once something changed and
//! Reset puts it all back, and Escape ends the editing before it closes
//! the editor.

use iced::keyboard::{Key, key};
use yapfast_core::{
    application::{ProfileEditor, ProfileText},
    chat::{OwnProfile, Profile},
};

use super::{change, interact, preview, shows};
use crate::{
    app::{App, Message},
    profile::{Event, editor::Event as EditorEvent},
};

const BAR: &str = "Careful — you have unsaved changes!";

/// The main profile's editor, open on what Discord has.
fn open() -> App {
    let (mut app, _folder) = preview();
    app.shell.frame.height = 1000.0;
    crate::window_bar::fit_window(&mut app);
    change(&mut app, |state| {
        state.discord_user = Some("42".into());
        let fallback = Profile {
            id: "42".into(),
            name: "Alice".into(),
            handle: "alice".into(),
            created: Some("May 4, 2024".into()),
            ..Default::default()
        };
        state.profile_editor = Some(ProfileEditor {
            profile: Some(OwnProfile {
                name: "Alice".into(),
                fallback,
                ..Default::default()
            }),
            name: "Alice".into(),
            ..Default::default()
        });
    });
    app
}

fn edit(event: EditorEvent) -> Message {
    Message::Profile(Event::Editor(event))
}

fn escape(app: &mut App) {
    let _ = app.update(Message::Key(
        Key::Named(key::Named::Escape),
        Default::default(),
    ));
}

#[test]
fn the_styles_panel_slides_unless_the_desktop_requests_reduced_motion() {
    use std::time::{Duration, Instant};

    let mut app = open();
    app.layout.sync_reduced_motion = true;
    app.layout.system_reduced_motion = false;
    let subscription = crate::profile::editor::styles_subscription;
    assert!(shows(&app, "Nameplate"));
    let _ = app.update(edit(EditorEvent::Side(false)));
    assert!(subscription(&app).is_some());
    assert!(shows(&app, "Nameplate"));
    let _ = app.update(edit(EditorEvent::StylesFrame(
        Instant::now() + Duration::from_secs(1),
    )));
    assert!(subscription(&app).is_none());
    assert!(!shows(&app, "Nameplate"));

    let _ = app.update(edit(EditorEvent::Side(true)));
    assert!(subscription(&app).is_some());
    assert!(!shows(&app, "Nameplate"));
    let _ = app.update(edit(EditorEvent::StylesFrame(
        Instant::now() + Duration::from_secs(1),
    )));
    assert!(subscription(&app).is_none());
    assert!(shows(&app, "Nameplate"));

    app.layout.system_reduced_motion = true;
    let _ = app.update(edit(EditorEvent::Side(false)));
    assert!(subscription(&app).is_none());
    assert!(!shows(&app, "Nameplate"));
    let _ = app.update(edit(EditorEvent::Side(true)));
    assert!(subscription(&app).is_none());
    assert!(shows(&app, "Nameplate"));
}

#[test]
fn the_main_profile_editor_shows_connected_accounts() {
    let mut app = open();
    assert!(shows(&app, "+  Add Connection"));
    change(&mut app, |state| {
        let editor = state.profile_editor.as_mut().expect("open");
        let profile = editor.profile.as_mut().expect("loaded");
        profile
            .fallback
            .connections
            .push(yapfast_core::chat::ProfileConnection {
                kind: "github".into(),
                name: "alice-codes".into(),
                verified: true,
                url: Some("https://github.com/alice-codes".into()),
                since: None,
            });
    });
    assert!(shows(&app, "alice-codes"));
    assert!(shows(&app, "+  Add Connection"));
}

#[test]
fn the_editor_expands_each_board_widget_separately() {
    use yapfast_core::chat::{ProfileGame, ProfileWidget};

    let mut app = open();
    app.shell.frame.width = 1600.0;
    crate::window_bar::fit_window(&mut app);
    change(&mut app, |state| {
        let editor = state.profile_editor.as_mut().expect("open");
        editor.profile.as_mut().expect("loaded").fallback.widgets = ["Favorites", "Want to Play"]
            .into_iter()
            .map(|title| ProfileWidget {
                title: title.into(),
                lists_games: true,
                games: (1..=9)
                    .map(|index| ProfileGame {
                        name: format!("{title} {index}"),
                        icon: (index == 9 && title == "Favorites")
                            .then(|| "https://cdn.discordapp.com/board/ninth.png".into()),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            })
            .collect();
    });
    let _ = app.update(edit(EditorEvent::Tab(crate::profile::look::Tab::Board)));
    assert!(super::present(&app, "Favorites 8"));
    assert!(super::present(&app, "Add up to 20 games"));
    assert!(super::present(&app, "Show more"));
    assert!(!super::present(&app, "Favorites 9"));
    let cover = "https://cdn.discordapp.com/board/ninth.png";
    assert!(
        !crate::profile::profile_pictures(app.ctx())
            .iter()
            .any(|url| url == cover)
    );
    let _ = app.update(edit(EditorEvent::ToggleBoardWidget(0)));
    assert!(super::present(&app, "Favorites 9"));
    assert!(super::present(&app, "Show less"));
    assert!(!super::present(&app, "Want to Play 9"));
    assert!(
        crate::profile::profile_pictures(app.ctx())
            .iter()
            .any(|url| url == cover)
    );
    let _ = app.update(edit(EditorEvent::ToggleBoardWidget(0)));
    assert!(!super::present(&app, "Favorites 9"));
    assert!(!super::present(&app, "Show less"));
}

#[test]
fn the_editor_shows_the_profile_and_the_bar_once_something_changed() {
    let mut app = open();
    assert!(shows(&app, "Alice") && shows(&app, "Member Since"));
    assert!(shows(&app, "Tell everyone a bit about yourself"));
    assert!(!shows(&app, BAR), "nothing to save yet");
    // The name becomes its field; what's typed shows on the card.
    let _ = app.update(edit(EditorEvent::Edit(Some(
        crate::profile::editor::Text::Name,
    ))));
    let _ = app.update(edit(EditorEvent::Write(ProfileText::Name, "Alicia".into())));
    let core = |app: &App| app.client.state().profile_editor.clone().expect("open");
    assert_eq!(core(&app).name, "Alicia");
    assert!(shows(&app, BAR));
    // Escape ends the editing and leaves the editor open.
    escape(&mut app);
    assert!(app.client.state().profile_editor.is_some());
    assert!(shows(&app, "Alicia"), "the card shows what's written");
    // Reset puts it back, and the bar goes.
    interact(&mut app, |ui| {
        ui.click("Reset").expect("Reset");
    });
    assert_eq!(core(&app).name, "Alice");
    assert!(!shows(&app, BAR));
    // Escape with nothing being edited closes it.
    escape(&mut app);
    assert!(app.client.state().profile_editor.is_none());
    assert!(!shows(&app, "Member Since"));
}

#[test]
fn a_bio_too_long_says_so_and_cant_be_saved() {
    let mut app = open();
    interact(&mut app, |ui| {
        ui.click("Tell everyone a bit about yourself")
            .expect("the bio");
    });
    let long = "a".repeat(yapfast_core::application::BIO_LIMIT + 3);
    let _ = app.update(edit(EditorEvent::Write(ProfileText::Bio, long)));
    assert!(shows(&app, "Too long by 3"));
    assert!(shows(&app, BAR));
    // Save Changes shows and does nothing while it's too long.
    interact(&mut app, |ui| {
        ui.click("Save Changes").expect("Save Changes shows");
    });
    assert!(
        !app.client
            .state()
            .profile_editor
            .as_ref()
            .expect("open")
            .saving
    );
    let _ = app.update(edit(EditorEvent::Write(ProfileText::Bio, "Hi".into())));
    interact(&mut app, |ui| {
        ui.click("Save Changes").expect("Save Changes");
    });
    assert!(
        app.client
            .state()
            .profile_editor
            .as_ref()
            .expect("open")
            .saving
    );
    assert!(shows(&app, "Saving..."));
}

#[test]
fn a_banner_colour_that_isnt_one_says_so() {
    let mut app = open();
    let _ = app.update(edit(EditorEvent::Picture(
        yapfast_core::chat::ProfilePicture::Banner,
    )));
    assert!(shows(&app, "Banner color"), "without Nitro, the colour");
    let _ = app.update(edit(EditorEvent::Write(ProfileText::Colour, "#12".into())));
    assert!(shows(&app, "Not a colour"));
    interact(&mut app, |ui| {
        ui.click("Default").expect("Default");
    });
    assert_eq!(
        app.client
            .state()
            .profile_editor
            .as_ref()
            .expect("open")
            .colour,
        ""
    );
    assert!(!shows(&app, "Not a colour"));
}

#[test]
fn the_effect_worn_shows_on_its_tile() {
    let mut app = open();
    assert!(!shows(&app, "Effect on"));
    change(&mut app, |state| {
        state
            .profile_effects
            .push(std::sync::Arc::new(yapfast_core::chat::ProfileEffect {
                sku: "9".into(),
                still: Some("effect-still".into()),
                layers: Vec::new(),
            }));
        let editor = state.profile_editor.as_mut().expect("open");
        let own = editor.profile.as_mut().expect("own");
        own.fallback.effect = Some("9".into());
    });
    // The tile is the effect's still over a little card, its picture
    // asked for; only an effect the client hasn't fetched says it's on.
    assert!(
        crate::profile::profile_pictures(app.ctx())
            .iter()
            .any(|url| url == "effect-still")
    );
    assert!(!shows(&app, "Effect on"));
    change(&mut app, |state| state.profile_effects.clear());
    assert!(shows(&app, "Effect on"));
}

#[test]
fn a_theme_colour_is_chosen_on_its_pad_or_by_its_code() {
    use crate::profile::editor::Pop;
    let mut app = open();
    // A theme takes Nitro.
    change(&mut app, |state| {
        state.profile_editor.as_mut().expect("open").premium = 2;
    });
    let core = |app: &App| app.client.state().profile_editor.clone().expect("open");
    let _ = app.update(edit(EditorEvent::Pop(Some(Pop::Top))));
    assert!(shows(&app, "#rrggbb"), "its code's field under the pad");
    // Dark blue: the hue's end of the square, halfway down.
    let _ = app.update(edit(EditorEvent::Hsv([240.0, 1.0, 0.5])));
    assert_eq!(core(&app).theme_top, "#000080");
    let _ = app.update(edit(EditorEvent::Write(
        ProfileText::ThemeTop,
        "#ff0000".into(),
    )));
    assert_eq!(core(&app).theme_top, "#ff0000");
    // The bottom colour's pad writes the bottom one.
    let _ = app.update(edit(EditorEvent::Pop(Some(Pop::Bottom))));
    let _ = app.update(edit(EditorEvent::Hsv([120.0, 1.0, 1.0])));
    assert_eq!(core(&app).theme_bottom, "#00ff00");
    assert_eq!(core(&app).theme_top, "#ff0000");
}

#[test]
fn the_name_style_tile_opens_its_window_which_applies_the_style_chosen() {
    use crate::profile::name_style::Event as Style;
    let mut app = open();
    let core = |app: &App| app.client.state().profile_editor.clone().expect("open");
    // Without Nitro the tile does nothing.
    interact(&mut app, |ui| {
        let _ = ui.click("Alice");
    });
    assert!(!shows(&app, "Change Display Name Style"));
    change(&mut app, |state| {
        state.profile_editor.as_mut().expect("open").premium = 2;
    });
    let _ = app.update(edit(EditorEvent::Style(Style::Open)));
    for words in ["Change Display Name Style", "Font", "Effect", "Colour"] {
        assert!(shows(&app, words), "{words}");
    }
    assert!(
        shows(&app, "does anyone read this?"),
        "the message's preview"
    );
    assert!(shows(&app, "Surprise Me") && shows(&app, "Apply"));
    // A gradient, its second end one's own blue.
    let _ = app.update(edit(EditorEvent::Style(Style::Effect(2))));
    let _ = app.update(edit(EditorEvent::Style(Style::Handle(1))));
    assert!(shows(&app, "fec491"), "the pad's code under it");
    let _ = app.update(edit(EditorEvent::Style(Style::Code("0000ff".into()))));
    // Escape closes the pad, then the window, keeping the editor.
    escape(&mut app);
    assert!(!shows(&app, "0000ff") && shows(&app, "Change Display Name Style"));
    let _ = app.update(edit(EditorEvent::Style(Style::Apply)));
    assert!(!shows(&app, "Change Display Name Style"));
    let applied = core(&app);
    assert_eq!(
        (applied.name_font, applied.name_effect, applied.name_colours),
        (Some(11), 2, vec![0x2dafa7, 0x0000ff])
    );
    assert!(shows(&app, BAR), "kept with the other edits until saved");
    // Opened again, it shows the style as it stands, and a click on the
    // dim closes it.
    let _ = app.update(edit(EditorEvent::Style(Style::Open)));
    let window = app
        .profiles
        .editor
        .get()
        .and_then(|editor| editor.style.as_ref());
    assert_eq!(
        window.map(|window| (window.ends.clone(), window.changed())),
        Some((["2dafa7".to_owned(), "0000ff".to_owned()], false))
    );
    let _ = app.update(edit(EditorEvent::Style(Style::Close)));
    escape(&mut app);
    assert!(app.client.state().profile_editor.is_none());
}

/// The bio as the core holds it.
fn bio(app: &App) -> String {
    app.client
        .state()
        .profile_editor
        .as_ref()
        .expect("open")
        .bio
        .clone()
}

/// The bio's field, opened by a click on its text.
fn edit_bio(app: &mut App) {
    interact(app, |ui| {
        ui.click("Tell everyone a bit about yourself")
            .expect("the bio");
    });
    assert!(shows(app, "You can use markdown and links if you'd like."));
}

#[test]
fn enter_in_the_bio_breaks_the_line_and_a_click_on_the_card_ends_the_editing() {
    let mut app = open();
    edit_bio(&mut app);
    interact(&mut app, |ui| {
        ui.click(iced::widget::Id::new("profile-edit-bio"))
            .expect("the bio's field");
        ui.typewrite("a");
        ui.tap_key(Key::Named(key::Named::Enter));
        ui.typewrite("b");
    });
    assert_eq!(bio(&app), "a\nb");
    assert!(
        shows(&app, "You can use markdown and links if you'd like."),
        "still editing"
    );
    // A click on the card's plain words, which nothing takes.
    interact(&mut app, |ui| {
        ui.click("Bio").expect("the bio's heading");
    });
    assert!(
        !shows(&app, "You can use markdown and links if you'd like."),
        "the editing ends"
    );
    assert!(
        app.client.state().profile_editor.is_some(),
        "the editor stays"
    );
}

#[test]
fn the_editors_tabs_say_what_the_profile_will_show() {
    let mut app = open();
    app.shell.frame.width = 1600.0;
    crate::window_bar::fit_window(&mut app);
    let _ = app.update(edit(EditorEvent::Tab(crate::profile::look::Tab::Board)));
    for words in [
        "Nothing on your board yet.",
        "Adding more from Yapfast is coming soon.",
    ] {
        assert!(shows(&app, words), "{words}");
    }
    let _ = app.update(edit(EditorEvent::Tab(crate::profile::look::Tab::Activity)));
    for words in ["Current activity", "Nothing going on right now."] {
        assert!(shows(&app, words), "{words}");
    }
    // While the profile is read, and once it couldn't be.
    change(&mut app, |state| {
        state.profile_editor.as_mut().expect("open").profile = None;
    });
    let _ = app.update(edit(EditorEvent::Tab(crate::profile::look::Tab::Board)));
    assert!(shows(&app, "Loading the board..."));
    change(&mut app, |state| {
        state.profile_editor.as_mut().expect("open").error = Some("Discord said no.".into());
    });
    assert!(shows(&app, "Couldn't load the board."));
}

/// A server's profile, open in Settings' Profiles as Edit server profile
/// opens it, on what Discord has.
fn open_server_page() -> App {
    let (mut app, _folder) = preview();
    app.shell.frame.height = 1000.0;
    crate::window_bar::fit_window(&mut app);
    change(&mut app, |state| {
        state.discord_user = Some("42".into());
        state.profile_editor = Some(ProfileEditor {
            page: true,
            server: Some("discord:10".into()),
            server_name: "Test".into(),
            may_rename: true,
            profile: Some(OwnProfile {
                pronouns: "she/her".into(),
                fallback: Profile {
                    id: "42".into(),
                    name: "Alice".into(),
                    handle: "alice".into(),
                    ..Default::default()
                },
                ..Default::default()
            }),
            pronouns: "she/her".into(),
            ..Default::default()
        });
    });
    let _ = app.settle();
    app
}

#[test]
fn edit_server_profile_opens_settings_on_profiles_with_the_servers_form() {
    let app = open_server_page();
    let settings = app.win.settings.get().expect("Settings open");
    assert_eq!(settings.section(), crate::settings::Section::Profiles);
    assert!(shows(&app, "Per-server Profiles") && shows(&app, "SERVER NICKNAME"));
    assert!(shows(&app, "PREVIEW"));
    // The card's editor over the window stays shut.
    assert!(!shows(&app, "Your profile in Test"));
    assert!(!shows(&app, BAR), "nothing to save yet");
}

#[test]
fn leaving_profiles_with_changes_shakes_the_bar_and_stays() {
    use crate::settings::{Event as SettingsEvent, Section};
    let mut app = open_server_page();
    let _ = app.update(edit(EditorEvent::Write(ProfileText::Name, "Ally".into())));
    assert!(shows(&app, BAR));
    // Close, Escape and another section stay on the page; so does the
    // other tab.
    let _ = app.update(crate::app::settings(SettingsEvent::Close));
    escape(&mut app);
    let _ = app.update(crate::app::settings(SettingsEvent::Open(Section::Account)));
    interact(&mut app, |ui| {
        ui.click("Main Profile").expect("the tab");
    });
    let settings = app.win.settings.get().expect("Settings stay open");
    assert_eq!(settings.section(), Section::Profiles);
    let core = app.client.state().profile_editor.clone().expect("open");
    assert!(!core.main() && core.name == "Ally", "what's written stays");
    // Reset, and then Settings close with the editor.
    interact(&mut app, |ui| {
        ui.click("Reset").expect("Reset");
    });
    let _ = app.update(crate::app::settings(SettingsEvent::Close));
    assert!(app.win.settings.get().is_none());
    assert!(app.client.state().profile_editor.is_none());
}

#[test]
fn the_tabs_move_between_the_main_profile_and_the_servers_to_choose_from() {
    let mut app = open_server_page();
    interact(&mut app, |ui| {
        ui.click("Main Profile").expect("the tab");
    });
    let core = app.client.state().profile_editor.clone().expect("open");
    assert!(core.page && core.main(), "the main profile's, in the page");
    assert!(shows(&app, "DISPLAY NAME") || shows(&app, "Loading your profile..."));
    interact(&mut app, |ui| {
        ui.click("Per-server Profiles").expect("the tab");
    });
    assert!(
        app.client.state().profile_editor.is_none(),
        "no server is chosen yet"
    );
    assert!(shows(&app, "Choose a server"));
    assert!(!shows(&app, "PREVIEW"));
}

#[test]
fn escape_on_profiles_closes_a_theme_colours_pad_before_settings() {
    use crate::profile::editor::Pop;
    let mut app = open_server_page();
    // The main profile's, with Nitro, which its theme takes.
    change(&mut app, |state| {
        let core = state.profile_editor.as_mut().expect("open");
        core.server = None;
        core.server_name.clear();
        core.premium = 2;
    });
    let _ = app.settle();
    let _ = app.update(edit(EditorEvent::Pop(Some(Pop::Top))));
    assert!(shows(&app, "#rrggbb"), "the pad is open");
    escape(&mut app);
    assert!(!shows(&app, "#rrggbb"), "Escape closes the pad");
    assert!(app.win.settings.get().is_some(), "and leaves Settings open");
    escape(&mut app);
    assert!(app.win.settings.get().is_none(), "then closes Settings");
}

#[test]
fn the_card_profile_dropdown_lists_discord_servers_and_keeps_the_selected_profile() {
    let mut app = open();
    change(&mut app, |state| {
        state.preview = false;
        state.account = Some("42".into());
        state.discord_online = true;
        state.servers = vec![
            std::sync::Arc::new(yapfast_core::chat::ChatServer {
                id: "discord:10".into(),
                name: "Profile Test Server".into(),
                discord: true,
                ..Default::default()
            }),
            std::sync::Arc::new(yapfast_core::chat::ChatServer {
                id: "matrix:10".into(),
                name: "Matrix Test Server".into(),
                ..Default::default()
            }),
        ];
    });
    interact(&mut app, |ui| {
        ui.click("Main Profile").expect("the profile dropdown");
    });
    assert!(shows(&app, "Profile Test Server"));
    assert!(!shows(&app, "Matrix Test Server"));
    interact(&mut app, |ui| {
        ui.click("Profile Test Server").expect("the server option");
    });
    let core = app.client.state().profile_editor.as_ref().expect("open");
    assert!(!core.page && core.server.as_deref() == Some("discord:10"));
    assert!(app.win.settings.get().is_none());
    assert!(shows(&app, "Your profile in Profile Test Server"));
    change(&mut app, |state| {
        state.profile_editor.as_mut().unwrap().profile = Some(OwnProfile::default());
    });
    interact(&mut app, |ui| {
        ui.click("Profile Test Server")
            .expect("the profile dropdown");
    });
    interact(&mut app, |ui| {
        ui.click("Main Profile").expect("the main profile option");
    });
    let core = app.client.state().profile_editor.as_ref().expect("open");
    assert!(!core.page && core.main());
}

#[test]
fn choosing_another_profile_with_unsaved_changes_shakes_the_bar_instead() {
    let mut app = open();
    change(&mut app, |state| {
        state.servers = vec![std::sync::Arc::new(yapfast_core::chat::ChatServer {
            id: "discord:10".into(),
            name: "Profile Test Server".into(),
            discord: true,
            ..Default::default()
        })];
    });
    let _ = app.update(edit(EditorEvent::Write(ProfileText::Name, "Alicia".into())));
    assert!(shows(&app, BAR));
    interact(&mut app, |ui| {
        ui.click("Main Profile").expect("the profile dropdown");
    });
    interact(&mut app, |ui| {
        ui.click("Profile Test Server").expect("the server option");
    });
    let core = app.client.state().profile_editor.as_ref().expect("open");
    assert!(core.main() && core.name == "Alicia", "the edit stays");
    let editor = app.profiles.editor.get().expect("the card");
    assert!(editor.shake.red, "the bar shakes");
}
