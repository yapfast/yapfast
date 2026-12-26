//! Right-click menus for participants and streams, including their audio controls.

use iced::{Point, Task, widget::operation};
use yapfast_core::{
    application::MenuChoice,
    chat::MemberChange,
    i18n::tr,
    voice::Command,
    volume::{self, Kind, MAX_PERCENT},
};

use crate::{
    app::{App, Message, NOBODY},
    call::{Focus, popout},
    controls::Check,
    menus::{Menu, MenuAct, MenuRow},
    pictures::Icon,
};

fn volume_row(kind: Kind, person: &str) -> MenuRow {
    let label = match kind {
        Kind::Voice => tr("User volume"),
        Kind::Stream => tr("Stream volume"),
    };
    let value = volume::to_slider(volume::get(kind, person)).round() as u32;
    MenuRow::plain(MenuAct::Volume(kind, value), label)
}

/// Play changes immediately, snapping near the default, and save on release.
pub(in crate::call) fn person_volume(app: &mut App, kind: Kind, value: u32, done: bool) {
    let Some(Menu {
        voice: Some((_, person)),
        rows,
        ..
    }) = &mut app.win.menu
    else {
        return;
    };
    let Some(row) = rows
        .iter_mut()
        .find(|row| matches!(row.act, MenuAct::Volume(k, _) if k == kind))
    else {
        return;
    };
    let value = value.min(u32::from(MAX_PERCENT));
    row.act = MenuAct::Volume(kind, value);
    let default = kind.default_gain();
    let gain = if (value as f32 - volume::to_slider(default)).abs() < 1.0 {
        default
    } else {
        volume::from_slider(value as f32)
    };
    volume::set(kind, person, gain);
    if done {
        let voice = &mut app.layout.voice;
        let (kept, key) = if kind == Kind::Stream {
            (&mut voice.stream_volumes, "stream_volumes")
        } else {
            (&mut voice.volumes, "volumes")
        };
        if gain == default {
            kept.remove(person);
        } else {
            kept.insert(person.clone(), gain);
        }
        crate::layout::store(app.client.root(), key, &*kept);
    }
}

/// A right click on a stage tile, its pop-out, or a participant in a list.
/// Stream tiles lead with playback. Participant menus keep call controls
/// together and leave account and relationship actions to the full menu.
pub(in crate::call) fn open_voice_menu(
    app: &mut App,
    window: Option<(iced::window::Id, iced::Size)>,
    tile: Option<Focus>,
    room: String,
    user: String,
    at: Point,
) -> Task<Message> {
    use MenuChoice as C;
    let core = &app.client.app;
    let state = app.client.state();
    let voice = &state.voice;
    let in_call = voice
        .participants
        .iter()
        .find(|p| p.person == user || p.id == user);
    let person = in_call.map_or(user, |p| p.person.clone());
    let listed = core.voice_person(&room, &person);
    let local = in_call.is_some_and(|p| p.local) || state.discord_user.as_ref() == Some(&person);
    let target = tile
        .as_ref()
        .or_else(|| window.and_then(|(id, _)| popout::find(app, id).map(|p| &p.tile)));
    let stream = matches!(target, Some(Focus::Stream(_) | Focus::OwnScreen));
    let watching = in_call.is_some_and(|p| voice.watching.iter().any(|w| w.user == p.id));
    let live = in_call.map_or_else(|| listed.is_some_and(|p| p.streaming), |p| p.streaming);

    let choice_row = |choice| {
        let ticked = match choice {
            C::LocalMute => Some(volume::muted(Kind::Voice, &person)),
            C::StreamMute => Some(volume::muted(Kind::Stream, &person)),
            C::SoundboardMute => Some(volume::soundboard_muted(&person)),
            C::DisableVideo => Some(app.layout.voice.video_disabled_people.contains(&person)),
            C::SelfMute => Some(voice.muted),
            C::SelfDeafen => Some(voice.deafened),
            C::ServerMute => Some(listed.is_some_and(|p| p.server_muted)),
            C::ServerDeafen => Some(listed.is_some_and(|p| p.server_deafened)),
            _ => None,
        };
        let mut row = MenuRow {
            danger: crate::person_menu::danger(choice),
            check: ticked.map_or(Check::None, Check::Box),
            ..MenuRow::new(
                MenuAct::Person(choice),
                crate::place_menus::label(choice),
                crate::place_menus::icon(choice),
            )
        };
        if choice == C::MoveTo {
            crate::person_menu::submenu(
                core,
                &mut row,
                choice,
                Some(&person),
                state.selected.as_deref(),
                Some((&room, &person)),
            );
        }
        row
    };

    let mut rows = Vec::new();
    let choices = if stream {
        Vec::new()
    } else {
        core.voice_person_choices(&room, &person)
    };
    match target {
        Some(Focus::OwnScreen) => {
            rows.push(MenuRow {
                check: Check::Box(!app.call.hide_own_screen),
                ..MenuRow::plain(MenuAct::ToggleOwnScreen, tr("Show My Screen Share"))
            });
            rows.push(MenuRow::new(
                MenuAct::StopSharing,
                "Stop sharing",
                Icon::ScreenShareOff,
            ));
            let submenu = super::share::live_quality_rows(voice);
            if !submenu.is_empty() {
                rows.push(MenuRow {
                    submenu,
                    ..MenuRow::plain(MenuAct::Event, "Stream Quality")
                });
            }
        }
        Some(Focus::Stream(id)) => {
            let action = if watching {
                MenuRow::new(MenuAct::StopWatching, "Stop watching", Icon::EyeOff)
            } else {
                MenuRow::new(
                    MenuAct::WatchStream {
                        alongside: window.is_some(),
                    },
                    "Watch stream",
                    Icon::Eye,
                )
            };
            rows.push(action.key(id));
        }
        _ => {
            for &choice in &choices {
                if matches!(choice, C::Profile | C::Message) {
                    rows.push(choice_row(choice));
                }
            }
        }
    }
    if let Some(tile) = &tile {
        rows.push(
            MenuRow::new(
                MenuAct::PopOut,
                popout::pop_out_label(app, tile),
                Icon::Link,
            )
            .key(popout::key(tile)),
        );
    }

    if !local {
        let audio = |rows: &mut Vec<MenuRow>, kind| {
            let mut slider = volume_row(kind, &person);
            slider.separated = !rows.is_empty();
            rows.push(slider);
            match kind {
                Kind::Stream if watching => rows.push(choice_row(C::StreamMute)),
                Kind::Stream => {}
                Kind::Voice => {
                    let mut mute = choice_row(C::LocalMute);
                    if stream || live {
                        mute.label = "Mute Voice".into();
                    }
                    rows.push(mute);
                    for choice in [C::SoundboardMute, C::DisableVideo] {
                        if choices.contains(&choice) {
                            rows.push(choice_row(choice));
                        }
                    }
                }
            }
        };
        // A stream can occupy the participant's only tile. Keep both
        // controls available, with the clicked source first.
        if stream {
            audio(&mut rows, Kind::Stream);
        }
        audio(&mut rows, Kind::Voice);
        if !stream && live {
            audio(&mut rows, Kind::Stream);
        }
    }
    let mut group = None;
    for choice in choices {
        if matches!(
            choice,
            C::Profile | C::Message | C::LocalMute | C::SoundboardMute | C::DisableVideo
        ) || (choice == C::CopyId && !app.layout.developer_mode)
        {
            continue;
        }
        let next = crate::place_menus::group_of(choice);
        let mut row = choice_row(choice);
        row.separated = group.replace(next) != Some(next) && !rows.is_empty();
        rows.push(row);
    }
    if rows.is_empty() {
        return Task::none();
    }
    app.win.menu = Some(Menu {
        voice: Some((room, person)),
        window,
        ..Menu::new(at, rows).width(crate::menus::FIELD_WIDTH)
    });
    operation::focus(NOBODY)
}

/// The name a group DM's member goes by in the ring menu: the member
/// list's, when it has them, else a nickname or their id.
fn member_name(app: &App, user: &str) -> String {
    let state = app.client.state();
    let listed = state
        .members
        .as_ref()
        .and_then(|members| members.as_ref().ok())
        .and_then(|members| members.iter().find(|member| member.id == user));
    match listed {
        Some(member) => app
            .layout
            .display_name(state, user, &member.name)
            .to_owned(),
        None => app.layout.display_name(state, user, user).to_owned(),
    }
}

/// The menu a right click on a group DM's call button opens: the people
/// the call can ring, each ticked, and Start Call.
pub(in crate::call) fn ring_menu(app: &mut App, at: Point) -> Task<Message> {
    let Some(room) = app.client.state().selected_room() else {
        return Task::none();
    };
    let (id, recipients) = (room.id.clone(), room.recipients.clone());
    let group = room.direct && room.person.is_none() && room.capabilities.dm_calls && !room.request;
    if !group || !app.client.state().can_join_voice(&id) {
        return Task::none();
    }
    let mut rows: Vec<MenuRow> = recipients
        .iter()
        .map(|user| {
            let name = member_name(app, user);
            MenuRow {
                check: Check::Box(true),
                ..MenuRow::plain(MenuAct::RingPick, name).key(user.clone())
            }
        })
        .collect();
    if rows.is_empty() {
        return Task::none();
    }
    rows.push(MenuRow {
        separated: true,
        ..MenuRow::new(MenuAct::RingStart, tr("Start Call"), Icon::Phone)
    });
    app.win.menu = Some(Menu {
        place: Some(id),
        ..Menu::new(at, rows).width(crate::menus::FIELD_WIDTH)
    });
    operation::focus(NOBODY)
}

pub(in crate::call) fn set_stream_muted(app: &mut App, person: String, muted: bool) {
    volume::mute(Kind::Stream, &person, muted);
    let people = &mut app.layout.voice.muted_streams;
    if muted {
        people.insert(person);
    } else {
        people.remove(&person);
    }
    crate::layout::store(app.client.root(), "muted_streams", &*people);
}

/// A row of someone's voice menu: a checkbox's new state, or what the
/// person menu does.
pub fn choose_voice(
    app: &mut App,
    room: String,
    user: String,
    choice: MenuChoice,
    ticked: Option<bool>,
) -> Task<Message> {
    use yapfast_core::application::Action;
    let keep = |key: &str, people: &mut std::collections::BTreeSet<String>, user: String, muted| {
        if muted {
            people.insert(user);
        } else {
            people.remove(&user);
        }
        crate::layout::store(app.client.root(), key, &*people);
    };
    let voice = &mut app.layout.voice;
    let member = |change| Action::ChangeMember {
        place: room.clone(),
        user: user.clone(),
        change,
    };
    let action = match (choice, ticked) {
        (MenuChoice::LocalMute, Some(muted)) => {
            volume::mute(Kind::Voice, &user, muted);
            keep("muted_people", &mut voice.muted_people, user, muted);
            None
        }
        (MenuChoice::StreamMute, Some(muted)) => {
            set_stream_muted(app, user, muted);
            None
        }
        (MenuChoice::SoundboardMute, Some(muted)) => {
            volume::mute_soundboard(&user, muted);
            keep(
                "soundboard_muted_people",
                &mut voice.soundboard_muted_people,
                user,
                muted,
            );
            None
        }
        (MenuChoice::DisableVideo, Some(disabled)) => {
            // The camera may have no stage slot after this change. Stop
            // every device for this person, including popped-out cameras.
            if disabled {
                for person in &app.client.state().voice.participants {
                    if !person.local
                        && person.person == user
                        && let Some(feed) = &person.video
                    {
                        feed.show_at(None);
                        feed.show_large(false);
                    }
                }
            }
            keep(
                "video_disabled_people",
                &mut voice.video_disabled_people,
                user,
                disabled,
            );
            // Checkbox clicks leave the menu open. Its Pop Out row now
            // refers to the avatar or the camera, whichever the tile shows.
            if let Some(mut menu) = app.win.menu.take() {
                if let Some(row) = menu.rows.iter_mut().find(|row| row.act == MenuAct::PopOut)
                    && let Some(tile) = popout::tile_of_key(&row.key)
                {
                    row.label = popout::pop_out_label(app, &tile).into();
                }
                app.win.menu = Some(menu);
            }
            crate::call::stage::keep_focus(app);
            crate::call::stage::place_videos(app);
            None
        }
        (MenuChoice::SelfMute, Some(muted)) => Some(Action::Voice(Command::Mute(muted))),
        (MenuChoice::SelfDeafen, Some(deafened)) => Some(Action::Voice(Command::Deafen(deafened))),
        (MenuChoice::ServerMute, Some(mute)) => Some(member(MemberChange::ServerMute(mute))),
        (MenuChoice::ServerDeafen, Some(deaf)) => Some(member(MemberChange::ServerDeafen(deaf))),
        (MenuChoice::Disconnect, _) => Some(member(MemberChange::Move(None))),
        (MenuChoice::Ring, _) => Some(Action::RingCall {
            room: room.clone(),
            recipients: Some(vec![user.clone()]),
        }),
        (MenuChoice::StopRinging, _) => Some(Action::StopRingingCall {
            room: room.clone(),
            recipients: vec![user.clone()],
        }),
        _ => {
            return crate::person_menu::choose_person(
                app,
                user,
                crate::person_menu::CONTEXT_MENU,
                choice,
                None,
            );
        }
    };
    match action {
        Some(action) => {
            app.client.dispatch(action);
            app.sync()
        }
        None => Task::none(),
    }
}
