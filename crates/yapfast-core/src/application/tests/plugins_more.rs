//! Round 14b in the application: what plugins ask of Yapfast's surfaces.

use super::*;
use crate::plugins::slots::{Output, Slots};
use crate::plugins::ui::PluginName;

/// A Discord channel open, with one plugin's slots kept.
fn discord_channel() -> Application {
    use yapfast_discord::ready::{Channel, Server};
    let mut app = connected();
    app.apply(discord_event(yapfast_discord::service::Snapshot {
        status: yapfast_discord::service::Status::Online,
        servers: vec![MarkedServer::from(Server {
            id: "10".into(),
            name: "Test".into(),
            text_channels: vec![Channel {
                id: "21".into(),
                name: "general".into(),
                ..Default::default()
            }],
            ..Default::default()
        })],
        ..Default::default()
    }));
    app.dispatch(Action::Navigate(Navigation::Server("discord:10".into())));
    app.dispatch(Action::SelectRoom("discord:10:21".into()));
    app.apply(Event::Timeline {
        room: "discord:10:21".into(),
        messages: timeline(vec![]),
    });
    app.state.plugin_slots = Some(Box::new(Slots::new(vec![PluginName {
        id: "com.example.picky".into(),
        name: "Picky".into(),
    }])));
    app
}

fn ask(app: &mut Application, pref: crate::plugins::prefs::Pref) {
    let slots = app.state.plugin_slots.as_mut().expect("slots");
    assert!(slots.apply(Output::Pref {
        plugin: "com.example.picky".into(),
        pref,
    }));
}

/// A plugin that asks a picked GIF and sticker go into the composer has
/// them do so, and the GIF tab opens on the favourites.
#[test]
fn a_plugin_has_picks_go_into_the_composer() {
    use crate::chat::Gif;
    use crate::plugins::prefs::{PickerOptions, Pref};
    let mut app = discord_channel();
    ask(
        &mut app,
        Pref::Picker(Some(PickerOptions {
            gif_insert: Some(true),
            gifs_favourites: Some(true),
            ..PickerOptions::default()
        })),
    );
    assert_eq!(app.plugin_picker().gif_insert, Some(true));
    app.dispatch(Action::OpenGifs);
    assert_eq!(app.state.gifs.view, crate::application::GifView::Favorites);
    app.state.gifs.results = vec![Gif {
        id: Some("id-cat".into()),
        url: "https://klipy.com/gifs/cat".into(),
        src: "https://static.klipy.com/cat.webp".into(),
        ..Default::default()
    }];
    app.dispatch(Action::SetDraft("Look".into()));
    let effects = app.dispatch(Action::PickGif {
        url: "https://klipy.com/gifs/cat".into(),
        insert: false,
    });
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Backend(Command::Send { .. }))),
        "nothing sent"
    );
    assert_eq!(app.state.draft(), "Look https://klipy.com/gifs/cat");

    // Taken back, a pick sends again.
    ask(&mut app, Pref::Picker(None));
    assert_eq!(app.plugin_picker(), PickerOptions::default());
}

/// A plugin's voice speed is what a voice message plays at.
#[test]
fn a_plugins_media_options_are_read_back_together() {
    use crate::plugins::prefs::{MediaOptions, Pref};
    let mut app = discord_channel();
    ask(
        &mut app,
        Pref::Media(Some(MediaOptions {
            voice_speed: Some(1.5),
            viewer_zoom: Some(true),
            ..MediaOptions::default()
        })),
    );
    let media = app.plugin_media();
    assert_eq!(media.voice_speed, Some(1.5));
    assert_eq!(media.viewer_zoom, Some(true));
    assert_eq!(media.video_loop, None);
}
