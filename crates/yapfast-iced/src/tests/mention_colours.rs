//! The mention badge on a server's tile in the rail and on a channel's row
//! takes the colour of the kind of ping it counts by default:
//! the theme's `mention-*` colours, the most important kind there on top,
//! and the count the total.

use iced::{Color, Settings};
use iced_test::Simulator;
use yapfast_core::{
    application::{Action, Navigation},
    mention::{MentionKind, MentionKinds},
    yapfast_discord::mention_kind::MentionKinds as Marked,
};

use super::{App, drawn, server::discord_server};
use crate::mention_badge;

/// The server, open, whose #general is marked with `kinds` of mentions.
fn marked(kinds: Marked) -> (App, tempfile::TempDir) {
    let (mut app, folder) = discord_server(0, move |server, marks| {
        let general = server.text_channels[0].id.clone();
        let channel = marks.channel_mut(server, &general).expect("#general");
        channel.mentions = kinds.total();
        channel.kinds = kinds;
    });
    app.client
        .dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    let _ = app.sync();
    (app, folder)
}

/// How many pixels of the window drawn are exactly `colour`.
fn pixels_of(app: &App, colour: Color) -> usize {
    let mut ui = Simulator::with_size(Settings::default(), app.shell.frame, app.view());
    let (_, _, rgba) = drawn(&mut ui);
    let [red, green, blue, _] = colour.into_rgba8();
    rgba.as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[..3] == [red, green, blue])
        .count()
}

#[test]
fn the_rail_tile_counts_the_total_in_the_colour_of_the_top_kind() {
    let (app, _folder) = marked(Marked {
        role: 1,
        everyone: 2,
        low: 1,
        ..Default::default()
    });
    let tile = app
        .rail
        .items
        .iter()
        .find(|item| item.id == "discord:10")
        .expect("the server's tile");
    assert_eq!(tile.badge, "4", "the count stays the total");
    assert_eq!(tile.badge_kind, MentionKind::Role, "a role over @everyone");

    // A mention by name is on top of every other.
    let (app, _folder) = marked(Marked {
        direct: 1,
        role: 1,
        ..Default::default()
    });
    let tile = app.rail.items.iter().find(|item| item.id == "discord:10");
    assert_eq!(tile.map(|tile| tile.badge_kind), Some(MentionKind::Direct));

    // A count without kinds, as Discord's read state gives, is direct.
    let (app, _folder) = discord_server(0, |_, _| {});
    let tile = app.rail.items.iter().find(|item| item.id == "discord:10");
    assert_eq!(tile.map(|tile| tile.badge.as_str()), Some("1"));
    assert_eq!(tile.map(|tile| tile.badge_kind), Some(MentionKind::Direct));
}

#[test]
fn the_badges_are_drawn_in_the_colour_of_their_kind() {
    let (quiet, _folder) = marked(Marked::default());
    let theme = quiet.theme.clone();
    let kinds = [
        (MentionKind::Direct, theme.mention_direct),
        (MentionKind::Role, theme.mention_role),
        (MentionKind::Everyone, theme.mention_everyone),
        (MentionKind::Low, theme.mention_low),
    ];
    // What of each colour is on screen with nothing to count.
    let before: Vec<usize> = kinds
        .iter()
        .map(|(_, colour)| pixels_of(&quiet, *colour))
        .collect();
    for (shown, (kind, _)) in kinds.iter().enumerate() {
        let counted = match kind {
            MentionKind::Direct => Marked {
                direct: 1,
                ..Default::default()
            },
            MentionKind::Role => Marked {
                role: 1,
                ..Default::default()
            },
            MentionKind::Everyone => Marked {
                everyone: 1,
                ..Default::default()
            },
            MentionKind::Low => Marked {
                low: 1,
                ..Default::default()
            },
        };
        let (app, _folder) = marked(counted);
        for (index, (_, colour)) in kinds.iter().enumerate() {
            let more = pixels_of(&app, *colour).saturating_sub(before[index]);
            if index == shown {
                // The tile's badge and the channel's row, at twice the size;
                // a count of one, which pops in, draws well over this.
                assert!(more > 200, "{kind:?} is drawn in its colour: {more} pixels");
            } else {
                assert!(
                    more < 40,
                    "{kind:?} is not drawn in {:?}: {more}",
                    kinds[index].0
                );
            }
        }
    }
}

#[test]
fn red_only_changes_existing_badges_and_reset_restores_their_colours() {
    use crate::app::settings;
    use crate::settings::{Card, Event, Pref, Section};

    let (mut app, data) = marked(Marked {
        role: 1,
        everyone: 2,
        ..Default::default()
    });
    let red = app.theme.danger;
    let teal = app.theme.mention_role;
    let before = pixels_of(&app, red);
    let (quiet, _folder) = marked(Marked::default());
    let baseline = pixels_of(&quiet, teal);
    // Finish the closing animation before taking each snapshot.
    let _ = app.open_settings(Section::Appearance);
    let _ = app.update(settings(Event::Pref(Pref::MentionColours(false))));
    let _ = app.close_settings();
    app.win.settings.gone();
    // A custom direct-mention colour must not replace the original red.
    app.theme.mention_direct = Color::BLACK;
    assert_eq!(
        super::start(&data, false).layout.prefs.mention_colours,
        Some(false)
    );
    for kind in [
        MentionKind::Direct,
        MentionKind::Role,
        MentionKind::Everyone,
        MentionKind::Low,
    ] {
        assert_eq!(
            mention_badge::colours(&app.ctx(), kind),
            (red, app.theme.on_danger)
        );
    }
    assert!(pixels_of(&app, red) > before + 200);
    assert!(pixels_of(&app, teal) < baseline + 40);
    let tile = app
        .rail
        .items
        .iter()
        .find(|item| item.id == "discord:10")
        .unwrap();
    assert_eq!(tile.badge, "3");
    assert_eq!(tile.badge_kind, MentionKind::Role);
    let _ = app.open_settings(Section::Appearance);
    let _ = app.update(settings(Event::Reset(Card::Sidebar)));
    let _ = app.close_settings();
    app.win.settings.gone();
    assert_eq!(
        super::start(&data, false).layout.prefs.mention_colours,
        Some(true)
    );
    assert!(pixels_of(&app, teal) > baseline + 200);
}

#[test]
fn a_badge_takes_its_colours_from_the_theme_and_a_direct_one_is_its_red() {
    let (app, _folder) = marked(Marked::default());
    let theme = &app.theme;
    assert_eq!(
        mention_badge::colours(&app.ctx(), MentionKind::Direct),
        (theme.danger, theme.on_danger),
        "by name is the red it always was"
    );
    let colours: Vec<Color> = [MentionKind::Role, MentionKind::Everyone, MentionKind::Low]
        .into_iter()
        .map(|kind| mention_badge::colours(&app.ctx(), kind).0)
        .collect();
    assert_eq!(
        colours,
        [
            theme.mention_role,
            theme.mention_everyone,
            theme.mention_low
        ]
    );
    assert!(
        colours.iter().all(|colour| *colour != theme.danger) && colours[0] != colours[1],
        "each kind has a colour of its own"
    );
    // Without a mention there's nothing to colour, and it reads as direct.
    assert_eq!(
        mention_badge::badge_for(MentionKinds::default()),
        (String::new(), MentionKind::Direct)
    );
}
