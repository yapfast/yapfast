//! Discord scheduled events: the editor, its fields, saving, cancelling,
//! starting and ending, and what the Events list and server menu offer.

#![cfg(feature = "discord")]

use super::*;
use crate::{
    chat::{EventKind, EventPhase, EventPreview},
    yapfast_discord::ready::permission,
};

/// The Discord server fixture with Alice's Mods role holding `bits`, online.
fn granted(bits: u64) -> Application {
    let app = discord_server_granting(bits);
    assert!(app.state.discord_online, "the fixture is online");
    assert_eq!(app.state.discord_user.as_deref(), Some("1"));
    app
}

/// Unix seconds for a local date and time, as the editor types them.
fn local(date: &str, time: &str) -> u64 {
    use chrono::TimeZone;
    let date = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
    let time = chrono::NaiveTime::parse_from_str(time, "%H:%M").unwrap();
    let at = chrono::Local
        .from_local_datetime(&date.and_time(time))
        .earliest()
        .unwrap();
    u64::try_from(at.timestamp()).unwrap()
}

/// An event in "Test" made by Alice, "1": in the Lounge unless it's
/// somewhere else.
fn preview(kind: EventKind, active: bool, over: bool) -> EventPreview {
    EventPreview {
        event: "11".into(),
        guild: "10".into(),
        name: "Alien meetup".into(),
        description: Some("Aliens only!".into()),
        starts_at: local("2030-06-15", "19:00"),
        ends_at: Some(local("2030-06-15", "21:00")),
        room: (kind != EventKind::External).then(|| "discord:10:14".into()),
        location: (kind == EventKind::External).then(|| "The park".into()),
        kind,
        creator_id: Some("1".into()),
        creator: Some("Alice".into()),
        interested_count: Some(7),
        image: None,
        active,
        over,
        interested: false,
    }
}

/// The [`DiscordCommand::SaveEvent`] among `effects`, if one was sent.
fn sent_save(effects: Vec<Effect>) -> Option<(String, Option<String>, chat::EventDraft)> {
    effects.into_iter().find_map(|effect| match effect {
        Effect::Backend(Command::Discord(DiscordCommand::SaveEvent {
            guild,
            event,
            draft,
        })) => Some((guild, event, *draft)),
        _ => None,
    })
}

/// Puts an event's dialog on screen, as its link or the Events list does
/// once Discord answered.
fn show(app: &mut Application, event: EventPreview, editable: bool) {
    app.state.scheduled_event = Some(EventDialog {
        event: Some(event.event.clone()),
        preview: Some(event),
        editable,
        ..EventDialog::default()
    });
}

#[test]
fn the_server_menu_offers_create_event_to_those_who_may_make_them() {
    use MenuChoice::*;
    let mut app = granted(permission::CONNECT);
    assert!(!app.menu_choices("discord:10").contains(&CreateEvent));
    assert!(!app.header_choices("discord:10").contains(&CreateEvent));
    app.dispatch(Action::OpenCreateEvent("discord:10".into()));
    assert!(app.state.event_editor.is_none());

    let mut app =
        granted(permission::CONNECT | permission::CREATE_EVENTS | permission::MANAGE_CHANNELS);
    let choices = app.menu_choices("discord:10");
    assert!(choices.contains(&CreateEvent), "{choices:?}");
    let header = app.header_choices("discord:10");
    assert!(
        header
            .windows(2)
            .any(|pair| pair == [CreateCategory, CreateEvent]),
        "after Create category in the header: {header:?}"
    );
    // Discord has to be connected to make one.
    app.state.discord_online = false;
    assert!(!app.menu_choices("discord:10").contains(&CreateEvent));
    app.state.discord_online = true;

    // The editor opens on the server's first voice channel this account may
    // use, at the next full hour for an hour.
    app.dispatch(Action::OpenCreateEvent("discord:10".into()));
    let editor = app.state.event_editor.clone().expect("the editor opens");
    assert_eq!(
        (editor.server.as_str(), editor.server_name.as_str()),
        ("discord:10", "Test")
    );
    assert_eq!(
        (editor.kind, editor.channel.as_deref()),
        (EventKind::Voice, Some("discord:10:14"))
    );
    assert!(editor.event.is_none() && editor.name.is_empty() && editor.description.is_empty());
    assert_eq!((editor.start_date.len(), editor.start_time.len()), (10, 5));
    assert_eq!((editor.end_date.len(), editor.end_time.len()), (10, 5));
    assert!(app.state.dialog_open(), "the editor counts as a dialog");
    assert!(!app.state.preview, "not the preview");
}

#[test]
fn creating_a_voice_event_saves_its_fields_as_a_draft() {
    let mut app = granted(permission::CONNECT | permission::CREATE_EVENTS);
    app.dispatch(Action::OpenCreateEvent("discord:10".into()));
    app.dispatch(Action::EventText(
        EventField::Name,
        "  Movie night  ".into(),
    ));
    app.dispatch(Action::EventText(
        EventField::Description,
        "Bring popcorn".into(),
    ));
    // A long name is cut to what Discord takes.
    app.dispatch(Action::EventText(EventField::Name, "A".repeat(120)));
    assert_eq!(
        app.state
            .event_editor
            .as_ref()
            .unwrap()
            .name
            .chars()
            .count(),
        EVENT_NAME_LIMIT
    );
    app.dispatch(Action::EventText(
        EventField::Name,
        "  Movie night  ".into(),
    ));
    let sent = sent_save(app.dispatch(Action::SaveEvent)).expect("saved");
    assert_eq!((sent.0.as_str(), sent.1), ("10", None));
    let draft = sent.2;
    assert_eq!(draft.name, "Movie night", "trimmed");
    assert_eq!(draft.description.as_deref(), Some("Bring popcorn"));
    assert_eq!(draft.kind, EventKind::Voice);
    assert_eq!(draft.room.as_deref(), Some("discord:10:14"));
    assert_eq!(draft.location, None);
    assert!(draft.starts_at.ends_with('Z') && draft.starts_at.contains('T'));
    assert!(
        draft
            .ends_at
            .as_deref()
            .is_some_and(|ends| ends.ends_with('Z') && ends > draft.starts_at.as_str())
    );
    let editor = app.state.event_editor.as_ref().expect("still open");
    assert!(editor.saving && editor.error.is_none());

    // While the save is under way, nothing typed, picked or pressed changes
    // the editor or closes it.
    app.dispatch(Action::EventText(EventField::Name, "Other".into()));
    app.dispatch(Action::EventKind(EventKind::External));
    app.dispatch(Action::CloseEventEditor);
    assert!(app.dispatch(Action::SaveEvent).is_empty());
    let editor = app.state.event_editor.as_ref().expect("still open");
    assert_eq!(
        (editor.name.as_str(), editor.kind),
        ("  Movie night  ", EventKind::Voice)
    );

    // Discord refusing keeps the editor open and says why; its answer with
    // the event closes the editor and shows the event.
    app.apply(Event::EventSaved {
        event: None,
        result: Err("Couldn't save the event: Missing Permissions".into()),
    });
    let editor = app.state.event_editor.as_ref().expect("still open");
    assert_eq!(
        (editor.saving, editor.error.as_deref()),
        (false, Some("Couldn't save the event: Missing Permissions"))
    );
    assert!(app.state.scheduled_event.is_none());
    app.dispatch(Action::SaveEvent);
    let saved = EventPreview {
        event: "21".into(),
        ..preview(EventKind::Voice, false, false)
    };
    app.apply(Event::EventSaved {
        event: None,
        result: Ok(saved.clone()),
    });
    assert!(app.state.event_editor.is_none());
    let dialog = app.state.scheduled_event.as_ref().expect("the event shows");
    assert_eq!(dialog.preview, Some(saved));
    assert!(dialog.editable, "its maker with Create Events may edit it");
    assert!(
        app.state.dialog_open(),
        "the event's dialog is open, and no editor"
    );
    assert!(app.state.event_editor.is_none());
}

#[test]
fn an_external_event_needs_a_place_and_an_end_after_its_start() {
    let mut app = granted(permission::CONNECT | permission::CREATE_EVENTS);
    app.dispatch(Action::OpenCreateEvent("discord:10".into()));
    // Somewhere else: the voice channel no longer applies.
    app.dispatch(Action::EventKind(EventKind::External));
    let editor = app.state.event_editor.as_ref().unwrap();
    assert_eq!(
        (editor.kind, editor.channel.as_deref()),
        (EventKind::External, None)
    );
    // Back to a voice channel: the Lounge again.
    app.dispatch(Action::EventKind(EventKind::Voice));
    assert_eq!(
        app.state.event_editor.as_ref().unwrap().channel.as_deref(),
        Some("discord:10:14")
    );
    app.dispatch(Action::EventKind(EventKind::External));

    let error = |app: &mut Application| -> Option<String> {
        assert!(sent_save(app.dispatch(Action::SaveEvent)).is_none());
        app.state
            .event_editor
            .as_ref()
            .and_then(|editor| editor.error.clone())
    };
    assert_eq!(error(&mut app).as_deref(), Some("Enter an event name."));
    app.dispatch(Action::EventText(EventField::Name, "Picnic".into()));
    assert_eq!(
        error(&mut app).as_deref(),
        Some("Enter where the event is.")
    );
    app.dispatch(Action::EventText(
        EventField::Location,
        "             ".into(),
    ));
    assert_eq!(
        error(&mut app).as_deref(),
        Some("Enter where the event is.")
    );
    app.dispatch(Action::EventText(EventField::Location, "The park".into()));
    // A local start and end, as typed.
    for (field, text) in [
        (EventField::StartDate, "2030-06-15"),
        (EventField::StartTime, "19:00"),
        (EventField::EndDate, "2030-06-15"),
        (EventField::EndTime, "21:00"),
    ] {
        app.dispatch(Action::EventText(field, text.into()));
    }
    // Without an end, somewhere else is refused.
    app.dispatch(Action::EventText(EventField::EndDate, String::new()));
    app.dispatch(Action::EventText(EventField::EndTime, String::new()));
    assert_eq!(
        error(&mut app).as_deref(),
        Some("An event somewhere else needs an end date and time.")
    );
    // An end before the start is refused.
    app.dispatch(Action::EventText(EventField::EndDate, "2030-06-15".into()));
    app.dispatch(Action::EventText(EventField::EndTime, "18:00".into()));
    assert_eq!(
        error(&mut app).as_deref(),
        Some("The event must end after it starts.")
    );
    // A date or time that isn't one is refused with what to type.
    app.dispatch(Action::EventText(EventField::EndTime, "9 pm".into()));
    assert_eq!(
        error(&mut app).as_deref(),
        Some("Enter an end date like 2026-12-31 and a time like 21:00, or leave both empty.")
    );
    app.dispatch(Action::EventText(
        EventField::StartDate,
        "15/06/2030".into(),
    ));
    assert_eq!(
        error(&mut app).as_deref(),
        Some("Enter a start date like 2026-12-31 and a time like 19:00.")
    );

    // Typed right, it saves: its place, and its times as UTC timestamps of
    // the local ones typed.
    app.dispatch(Action::EventText(
        EventField::StartDate,
        "2030-06-15".into(),
    ));
    app.dispatch(Action::EventText(EventField::EndTime, "21:00".into()));
    let sent = sent_save(app.dispatch(Action::SaveEvent)).expect("saved");
    let draft = sent.2;
    assert_eq!(
        (draft.kind, draft.room, draft.location.as_deref()),
        (EventKind::External, None, Some("The park"))
    );
    let starts = chrono::DateTime::parse_from_rfc3339(&draft.starts_at).unwrap();
    let ends = chrono::DateTime::parse_from_rfc3339(draft.ends_at.as_deref().unwrap()).unwrap();
    assert_eq!(
        u64::try_from(starts.timestamp()).unwrap(),
        local("2030-06-15", "19:00")
    );
    assert_eq!(
        u64::try_from(ends.timestamp()).unwrap(),
        local("2030-06-15", "21:00")
    );
}

#[test]
fn a_voice_event_may_leave_its_end_empty_but_a_stage_channel_is_needed_for_stage() {
    let mut app = granted(permission::CONNECT | permission::CREATE_EVENTS);
    app.dispatch(Action::OpenCreateEvent("discord:10".into()));
    app.dispatch(Action::EventText(EventField::Name, "Movie night".into()));
    app.dispatch(Action::EventText(
        EventField::StartDate,
        "2030-06-15".into(),
    ));
    app.dispatch(Action::EventText(EventField::StartTime, "19:00".into()));
    app.dispatch(Action::EventText(EventField::EndDate, String::new()));
    app.dispatch(Action::EventText(EventField::EndTime, String::new()));
    let sent = sent_save(app.dispatch(Action::SaveEvent)).expect("saved without an end");
    assert_eq!(sent.2.ends_at, None);
    assert_eq!(sent.2.room.as_deref(), Some("discord:10:14"));

    // No stage channel in "Test": picking one has none to pick, and saving
    // says so.
    let mut app = granted(permission::CONNECT | permission::CREATE_EVENTS);
    app.dispatch(Action::OpenCreateEvent("discord:10".into()));
    app.dispatch(Action::EventKind(EventKind::Stage));
    assert_eq!(
        app.state.event_editor.as_ref().unwrap().channel,
        None,
        "no stage channels to pick"
    );
    app.dispatch(Action::EventText(EventField::Name, "Talk".into()));
    assert!(sent_save(app.dispatch(Action::SaveEvent)).is_none());
    assert_eq!(
        app.state.event_editor.as_ref().unwrap().error.as_deref(),
        Some("Choose a stage channel.")
    );
    // A channel that isn't offered isn't taken.
    app.dispatch(Action::EventChannel("discord:10:11".into()));
    assert_eq!(app.state.event_editor.as_ref().unwrap().channel, None);
}

#[test]
fn editing_an_event_opens_on_it_and_closing_returns_to_its_dialog() {
    let mut app = granted(permission::CONNECT | permission::CREATE_EVENTS);
    let event = preview(EventKind::Voice, false, false);
    show(&mut app, event.clone(), true);
    let effects = app.dispatch(Action::EditEvent);
    assert!(effects.is_empty());
    assert!(
        app.state.scheduled_event.is_none(),
        "the editor takes its place"
    );
    let editor = app.state.event_editor.clone().expect("the editor opens");
    assert_eq!(
        (
            editor.event.as_deref(),
            editor.kind,
            editor.channel.as_deref()
        ),
        (Some("11"), EventKind::Voice, Some("discord:10:14"))
    );
    assert_eq!(
        (editor.start_date.as_str(), editor.start_time.as_str()),
        ("2030-06-15", "19:00")
    );
    assert_eq!(
        (editor.end_date.as_str(), editor.end_time.as_str()),
        ("2030-06-15", "21:00")
    );
    assert_eq!(
        (editor.name.as_str(), editor.description.as_str()),
        ("Alien meetup", "Aliens only!")
    );

    // Closing it without saving brings its dialog back as it was.
    assert!(app.dispatch(Action::CloseEventEditor).is_empty());
    assert!(app.state.event_editor.is_none());
    assert_eq!(
        app.state
            .scheduled_event
            .as_ref()
            .and_then(|dialog| dialog.preview.clone()),
        Some(event.clone())
    );

    // Changing it saves with its id and the changed draft; Discord's answer
    // updates its dialog.
    app.dispatch(Action::EditEvent);
    app.dispatch(Action::EventText(EventField::Name, "Bigger meetup".into()));
    let sent = sent_save(app.dispatch(Action::SaveEvent)).expect("saved");
    assert_eq!((sent.0.as_str(), sent.1.as_deref()), ("10", Some("11")));
    assert_eq!(sent.2.name, "Bigger meetup");
    let changed = EventPreview {
        name: "Bigger meetup".into(),
        ..event
    };
    app.apply(Event::EventSaved {
        event: Some("11".into()),
        result: Ok(changed.clone()),
    });
    assert!(app.state.event_editor.is_none());
    let dialog = app
        .state
        .scheduled_event
        .as_ref()
        .expect("the dialog shows");
    assert_eq!(dialog.preview, Some(changed));
    assert!(dialog.editable);
}

#[test]
fn cancelling_an_event_asks_first_and_closes_it_when_discord_agrees() {
    let mut app = granted(permission::CONNECT | permission::CREATE_EVENTS);
    show(&mut app, preview(EventKind::Voice, false, false), true);
    app.dispatch(Action::EditEvent);
    // The first press asks, with no command; Keep Event takes the question
    // back.
    assert!(app.dispatch(Action::CancelEvent).is_empty());
    assert!(app.state.event_editor.as_ref().unwrap().confirming_cancel);
    app.dispatch(Action::KeepEvent);
    assert!(!app.state.event_editor.as_ref().unwrap().confirming_cancel);
    // The second press cancels it at Discord.
    app.dispatch(Action::CancelEvent);
    let effects = app.dispatch(Action::CancelEvent);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::CancelEvent { guild, event }))]
            if guild == "10" && event == "11"
    ));
    assert!(app.state.event_editor.as_ref().unwrap().saving);
    // Discord refusing keeps the editor open with why, and no question.
    app.apply(Event::EventCanceled {
        event: "11".into(),
        result: Err("Couldn't cancel the event: Missing Permissions".into()),
    });
    let editor = app.state.event_editor.as_ref().expect("still open");
    assert_eq!(
        (
            editor.saving,
            editor.confirming_cancel,
            editor.error.as_deref()
        ),
        (
            false,
            false,
            Some("Couldn't cancel the event: Missing Permissions")
        )
    );
    // Trying again and Discord agreeing closes the editor and its dialog.
    app.dispatch(Action::CancelEvent);
    app.dispatch(Action::CancelEvent);
    app.apply(Event::EventCanceled {
        event: "11".into(),
        result: Ok(()),
    });
    assert!(app.state.event_editor.is_none());
    assert!(app.state.scheduled_event.is_none());
}

#[test]
fn only_the_maker_with_create_events_or_manage_events_may_change_an_event() {
    let mut app = granted(permission::CONNECT | permission::CREATE_EVENTS);
    let mine = preview(EventKind::Voice, false, false);
    assert!(app.may_edit_event(&mine));
    let theirs = EventPreview {
        creator_id: Some("99".into()),
        ..mine.clone()
    };
    assert!(
        !app.may_edit_event(&theirs),
        "not hers to change with Create Events alone"
    );
    // Without any permission, not even her own.
    let mut plain = granted(permission::CONNECT);
    assert!(!plain.may_edit_event(&mine));
    // Manage Events edits anyone's.
    let manager = granted(permission::CONNECT | permission::MANAGE_EVENTS);
    assert!(manager.may_edit_event(&theirs));

    // A dialog this account may not edit offers neither Edit Event nor
    // starting or ending it.
    show(&mut plain, mine, false);
    assert!(plain.dispatch(Action::EditEvent).is_empty());
    assert!(plain.dispatch(Action::StartEvent).is_empty());
    assert!(plain.state.event_editor.is_none());
    assert!(plain.dispatch(Action::CloseEventEditor).is_empty());

    // An event somewhere else can be edited, but not started or ended by
    // hand: Discord starts and ends it on the clock.
    show(&mut app, preview(EventKind::External, false, false), true);
    assert!(app.dispatch(Action::StartEvent).is_empty());
    assert!(app.dispatch(Action::EndEvent).is_empty());
    assert!(!app.state.scheduled_event.as_ref().unwrap().changing);
    assert!(app.dispatch(Action::EditEvent).is_empty());
    let editor = app.state.event_editor.as_ref().expect("the editor opens");
    assert_eq!(
        (
            editor.kind,
            editor.channel.as_deref(),
            editor.location.as_str()
        ),
        (EventKind::External, None, "The park")
    );
}

#[test]
fn a_voice_event_starts_and_ends_from_its_dialog() {
    let mut app = granted(permission::CONNECT | permission::CREATE_EVENTS);
    show(&mut app, preview(EventKind::Voice, false, false), true);
    let prompt = app.state.event_prompt(false).expect("the prompt");
    assert!(prompt.can_edit && prompt.can_start && !prompt.can_end);
    let effects = app.dispatch(Action::StartEvent);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::SetEventStatus {
            guild,
            event,
            phase: EventPhase::Active,
        }))] if guild == "10" && event == "11"
    ));
    let dialog = app.state.scheduled_event.as_ref().unwrap();
    assert!(dialog.changing && !dialog.marking);
    // Interest waits while the status changes.
    assert!(app.dispatch(Action::ToggleEventInterest).is_empty());
    // Discord's answer shows it happening now; now it can be ended.
    let live = preview(EventKind::Voice, true, false);
    app.apply(Event::EventStatusSet {
        event: "11".into(),
        result: Ok(live.clone()),
    });
    let dialog = app.state.scheduled_event.as_ref().unwrap();
    assert_eq!(dialog.preview, Some(live));
    assert!(!dialog.changing);
    let prompt = app.state.event_prompt(false).expect("the prompt");
    assert!(!prompt.can_start && prompt.can_end);
    let effects = app.dispatch(Action::EndEvent);
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(
            DiscordCommand::SetEventStatus {
                phase: EventPhase::Completed,
                ..
            }
        ))]
    ));
    // A refusal says why in the dialog.
    app.apply(Event::EventStatusSet {
        event: "11".into(),
        result: Err("Couldn't change the event: Missing Permissions".into()),
    });
    let dialog = app.state.scheduled_event.as_ref().unwrap();
    assert!(!dialog.changing);
    assert_eq!(
        dialog.error.as_deref(),
        Some("Couldn't change the event: Missing Permissions")
    );
}

#[test]
fn the_events_list_opens_an_event_and_the_editor_closes_with_its_account() {
    let mut app = granted(permission::CONNECT | permission::CREATE_EVENTS);
    let effects = app.dispatch(Action::OpenEvent {
        guild: "10".into(),
        event: "11".into(),
    });
    assert!(matches!(
        effects.as_slice(),
        [Effect::Backend(Command::Discord(DiscordCommand::ResolveEvent { guild, event }))]
            if guild == "10" && event == "11"
    ));
    let dialog = app.state.scheduled_event.as_ref().unwrap();
    assert!(dialog.resolving && dialog.event.as_deref() == Some("11"));
    // Once Discord answers, the dialog knows whether this account may edit it.
    app.apply(Event::EventResolved {
        event: "11".into(),
        result: Ok(preview(EventKind::Voice, false, false)),
    });
    assert!(app.state.scheduled_event.as_ref().unwrap().editable);

    // Switching or unlinking the account closes the editor, even mid-save.
    app.dispatch(Action::OpenCreateEvent("discord:10".into()));
    app.dispatch(Action::EventText(EventField::Name, "Movie night".into()));
    app.dispatch(Action::SaveEvent);
    assert!(app.state.event_editor.is_some());
    app.apply(Event::DiscordUnlinked);
    assert!(app.state.event_editor.is_none());
    assert!(app.state.scheduled_event.is_none());
}
