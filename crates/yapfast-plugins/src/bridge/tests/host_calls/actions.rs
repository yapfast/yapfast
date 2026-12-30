use super::*;

type Action = (&'static str, serde_json::Value, Option<Capability>, AppCall);

fn curated_actions() -> Vec<Action> {
    let picture = call::base64::encode(&[0x89, b'P', b'N', b'G']);
    vec![
        (
            call::method::DISCORD_SET_STATUS,
            serde_json::json!({ "status": "dnd" }),
            Some(Capability::PresenceWrite),
            AppCall::SetStatus {
                status: "dnd".into(),
            },
        ),
        (
            call::method::DISCORD_SET_CUSTOM_STATUS,
            serde_json::json!({ "text": "away", "clear_after": 600 }),
            Some(Capability::PresenceWrite),
            AppCall::SetCustomStatus {
                emoji: None,
                text: "away".into(),
                clear_after: Some(600),
            },
        ),
        (
            call::method::DISCORD_SET_ACTIVITY,
            serde_json::json!({ "enabled": true }),
            Some(Capability::PresenceWrite),
            AppCall::SetActivity { enabled: true },
        ),
        (
            call::method::DISCORD_CLEAR_ACTIVITY,
            serde_json::Value::Null,
            Some(Capability::PresenceWrite),
            AppCall::SetActivity { enabled: false },
        ),
        (
            call::method::DISCORD_MARK_READ,
            serde_json::json!({ "room": "room-1" }),
            Some(Capability::NotificationsManage),
            AppCall::MarkRead {
                room: "room-1".into(),
            },
        ),
        (
            call::method::DISCORD_SET_MUTE,
            serde_json::json!({ "room": "room-1", "muting": { "minutes": 30 } }),
            Some(Capability::NotificationsManage),
            AppCall::SetMute {
                room: "room-1".into(),
                muting: yapfast_plugin_api::call::Mute::Minutes(30),
            },
        ),
        (
            call::method::DISCORD_OPEN_ROOM,
            serde_json::json!({ "room": "room-1" }),
            None,
            AppCall::OpenRoom {
                room: "room-1".into(),
            },
        ),
        (
            call::method::UI_OPEN_BESIDE,
            serde_json::json!({ "room": "room-1" }),
            None,
            AppCall::OpenBeside {
                room: "room-1".into(),
            },
        ),
        (
            call::method::DISCORD_MODERATE,
            serde_json::json!({ "server": "discord:1", "person": "2", "action": "kick" }),
            Some(Capability::ServersManage),
            AppCall::Moderate(call::Moderate {
                server: "1".into(),
                person: "2".into(),
                action: "kick".into(),
                ..Default::default()
            }),
        ),
        (
            call::method::SERVERS_FOLDERS,
            serde_json::json!({}),
            Some(Capability::ServersRead),
            AppCall::Folders,
        ),
        (
            call::method::SERVERS_ARRANGE,
            serde_json::json!({ "entries": [{ "servers": ["discord:1"] }] }),
            Some(Capability::ServersArrange),
            AppCall::Arrange(vec![call::RailEntry {
                folder: None,
                servers: vec!["discord:1".into()],
            }]),
        ),
        (
            call::method::DISCORD_INVITE,
            serde_json::json!({ "code": "abc" }),
            Some(Capability::ServersRead),
            AppCall::Invite { code: "abc".into() },
        ),
        (
            call::method::UI_OPEN_INVITE,
            serde_json::json!({ "code": "discord.gg/abc" }),
            None,
            AppCall::OpenInvite {
                code: "discord.gg/abc".into(),
            },
        ),
        (
            // With `video` it needs `voice.camera` too (`voice`).
            call::method::VOICE_JOIN,
            serde_json::json!({ "room": "room-1" }),
            Some(Capability::VoiceControl),
            AppCall::VoiceJoin {
                room: "room-1".into(),
                video: false,
            },
        ),
        (
            call::method::VOICE_LEAVE,
            serde_json::json!({}),
            Some(Capability::VoiceControl),
            AppCall::VoiceLeave,
        ),
        (
            call::method::UI_CLOSE_BESIDE,
            serde_json::json!({}),
            None,
            AppCall::CloseBeside,
        ),
        (
            call::method::UI_SWAP_BESIDE,
            serde_json::json!({}),
            None,
            AppCall::SwapBeside,
        ),
        (
            call::method::DISCORD_START_REPLY,
            serde_json::json!({ "room": "room-1", "message": "message-1" }),
            None,
            AppCall::StartReply {
                room: "room-1".into(),
                message: "message-1".into(),
            },
        ),
        (
            call::method::DISCORD_START_EDIT,
            serde_json::json!({ "room": "room-1", "message": "message-1" }),
            None,
            AppCall::StartEdit {
                room: "room-1".into(),
                message: "message-1".into(),
            },
        ),
        (
            call::method::DISCORD_REACTORS,
            serde_json::json!({ "room": "room-1", "message": "message-1" }),
            Some(Capability::MessagesRead),
            AppCall::Reactors {
                room: "room-1".into(),
                message: "message-1".into(),
            },
        ),
        (
            call::method::DISCORD_PAUSE_INVITES,
            serde_json::json!({ "server": "discord:1", "invites": true, "hours": 1 }),
            Some(Capability::ServersManage),
            AppCall::PauseInvites {
                server: "1".into(),
                invites: true,
                dms: false,
                hours: 1,
            },
        ),
        (
            call::method::DISCORD_ADD_EMOJI,
            serde_json::json!({ "server": "discord:1", "name": "bug", "image_base64": picture }),
            Some(Capability::ServersManage),
            AppCall::AddEmoji {
                server: "1".into(),
                name: "bug".into(),
                image: vec![0x89, b'P', b'N', b'G'],
            },
        ),
        (
            call::method::DISCORD_ADD_STICKER,
            serde_json::json!({ "server": "discord:1", "name": "bug", "image_base64": picture }),
            Some(Capability::ServersManage),
            AppCall::AddSticker {
                server: "1".into(),
                name: "bug".into(),
                tags: String::new(),
                description: String::new(),
                image: vec![0x89, b'P', b'N', b'G'],
            },
        ),
        (
            call::method::AUDIO_PLAY,
            serde_json::json!({ "sound_base64": call::base64::encode(b"a sound") }),
            Some(Capability::AudioPlay),
            AppCall::PlaySound {
                sound: b"a sound".to_vec(),
                volume: None,
            },
        ),
        (
            call::method::AUDIO_SPEAK,
            serde_json::json!({ "text": "the build failed" }),
            Some(Capability::AudioSpeak),
            AppCall::Speak {
                text: "the build failed".into(),
                voice: None,
                rate: None,
                volume: None,
            },
        ),
    ]
}

pub(super) fn ask_action(
    method: &str,
    payload: serde_json::Value,
    capabilities: &[&str],
) -> (HostReturn, std::sync::mpsc::Receiver<Notice>) {
    let (_directory, plugin, shared, notices) = setup(&action_manifest(capabilities));
    // A person clicked a moment ago, so only the capability can refuse
    // what the call asks for.
    shared.gesture(&plugin);
    let answer = call_host(&shared, &plugin, method, payload);
    (answer, notices)
}

#[test]
fn every_curated_action_needs_its_capability_and_then_reaches_the_application() {
    for (method, payload, capability, expected) in curated_actions() {
        if let Some(capability) = capability {
            let (answer, notices) = ask_action(method, payload.clone(), &[]);
            let HostReturn::Denied { reason } = answer else {
                panic!("{method} should need `{capability}`: {answer:?}");
            };
            assert!(
                reason.contains(capability.as_str()),
                "{method} names the capability it needs: {reason}"
            );
            assert!(
                notices.try_recv().is_err(),
                "{method} reaches no one without `{capability}`"
            );
        }

        let declared: Vec<&str> = capability.map(|c| vec![c.as_str()]).unwrap_or_default();
        let (answer, notices) = ask_action(method, payload, &declared);
        assert!(
            matches!(answer, HostReturn::Pending { .. }),
            "with its capability {method} waits for the application: {answer:?}"
        );
        let notice = notices
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or_else(|_| panic!("{method} should reach the application"));
        let Notice::Call { request, .. } = notice else {
            panic!("{method} asks the application: {notice:?}");
        };
        assert_eq!(request, expected, "{method}");
    }
}
