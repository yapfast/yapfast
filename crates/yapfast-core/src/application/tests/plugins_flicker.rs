//! What plugins put beside people's names never blinks out while it refreshes:
//! each test records what a frame would draw after every step of a refresh,
//! and fails on a frame that draws the row without what was there before.

use super::*;
use crate::plugins::slots::{Badge, Output, Slots};
use crate::plugins::state::Notice;
use crate::plugins::ui::PluginName;

const TAGS: &str = "dev.local.tags";
const BADGES: &str = "dev.local.badges";

fn member(id: &str) -> ChatMember {
    ChatMember {
        bot: false,
        id: id.into(),
        name: id.into(),
        username: None,
        role: Role::Member,
        avatar: None,
        decoration: None,
        nameplate: None,
        style: None,
        group: None,
        presence: None,
        color: None,
        activity: None,
        activities: Default::default(),
        roles: Default::default(),
        timed_out_until: None,
        tag: None,
        group_icon: None,
        role_icon: None,
        boosting_since: None,
        color_end: None,
    }
}

fn with_badgers() -> Application {
    let mut app = connected();
    app.dispatch(Action::Navigate(Navigation::Server("friends".into())));
    app.state.plugin_slots = Some(Box::new(Slots::new(
        [TAGS, BADGES]
            .into_iter()
            .map(|id| PluginName {
                id: id.into(),
                name: id.into(),
            })
            .collect(),
    )));
    app
}

fn answer(app: &mut Application, plugin: &str, member: &str, text: &str) {
    let badge = Badge::parse(&serde_json::json!({ "text": text })).expect("a badge");
    app.apply(Event::Plugin(crate::application::plugins::News::Notice(
        Notice::Slot(Output::MemberBadge {
            plugin: plugin.into(),
            member: member.into(),
            badge: Some(badge),
        }),
    )));
}

/// What the member list's row for `member` draws now, in order.
fn frame(app: &Application, member: &str) -> Vec<String> {
    app.state
        .plugin_slots
        .as_deref()
        .map(|slots| {
            slots
                .badges(member)
                .map(|(plugin, badge)| format!("{}:{}", plugin.id, badge.text))
                .collect()
        })
        .unwrap_or_default()
}

/// A new snapshot of the same room's member list (Discord sends one whenever
/// someone's presence or roles move) asks the plugins again; every frame
/// until they answer still draws the badges they gave before, in the same
/// order, and the new answers replace them in place.
#[test]
fn a_new_member_snapshot_keeps_the_badges_drawn_until_they_are_answered_again() {
    let mut app = with_badgers();
    let room = app.state.selected.clone().expect("a room is open");
    let people = || Ok(vec![member("@bob:test")]);
    app.apply(Event::Members {
        room: room.clone(),
        members: people(),
    });
    app.dispatch(Action::VisibleMembers {
        room: room.clone(),
        ids: vec!["@bob:test".into()],
    });
    answer(&mut app, TAGS, "@bob:test", "ADMIN");
    answer(&mut app, BADGES, "@bob:test", "Nitro");
    let drawn = frame(&app, "@bob:test");
    assert_eq!(drawn, ["dev.local.tags:ADMIN", "dev.local.badges:Nitro"]);

    let mut frames = vec![drawn.clone()];
    // The snapshot, then the window reporting the rows in sight again.
    app.apply(Event::Members {
        room: room.clone(),
        members: people(),
    });
    frames.push(frame(&app, "@bob:test"));
    app.dispatch(Action::VisibleMembers {
        room,
        ids: vec!["@bob:test".into()],
    });
    frames.push(frame(&app, "@bob:test"));
    {
        let slots = app.state.plugin_slots.as_deref().expect("slots");
        assert_eq!(
            slots.members_asked("@bob:test"),
            0,
            "both plugins are asked again"
        );
    }
    // The plugins answer again, the second one first.
    answer(&mut app, BADGES, "@bob:test", "Nitro");
    frames.push(frame(&app, "@bob:test"));
    answer(&mut app, TAGS, "@bob:test", "ADMIN");
    frames.push(frame(&app, "@bob:test"));
    for (step, drawn_then) in frames.iter().enumerate() {
        assert_eq!(
            drawn_then, &drawn,
            "frame {step} of the refresh drew the row otherwise: {frames:?}"
        );
    }

    // Another room's list is other people: what was said goes with it. The
    // room is opened as a click opens it, which starts its list afresh.
    app.dispatch(Action::SelectRoom("games".into()));
    assert_eq!(app.state.selected.as_deref(), Some("games"));
    app.dispatch(Action::VisibleMembers {
        room: "games".into(),
        ids: vec!["@bob:test".into()],
    });
    assert!(
        frame(&app, "@bob:test").is_empty(),
        "another room's list starts bare"
    );
}
