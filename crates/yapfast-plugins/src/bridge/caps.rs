use super::*;

/// Whether a method is one the application answers rather than this thread.
pub(super) fn is_app_call(method: &str) -> bool {
    matches!(
        method,
        call::method::MESSAGES_SEND
            | call::method::MESSAGES_EDIT
            | call::method::MESSAGES_DELETE
            | call::method::MESSAGES_REACT
            | call::method::MESSAGES_JUMP_TO
            | call::method::COMPOSER_GET_DRAFT
            | call::method::COMPOSER_SET_DRAFT
            | call::method::COMPOSER_INSERT
            | call::method::NOTIFY_SEND
            | call::method::CLIPBOARD_WRITE
            | call::method::OPEN_URL
            | call::method::DISCORD_SET_STATUS
            | call::method::DISCORD_SET_CUSTOM_STATUS
            | call::method::DISCORD_SET_ACTIVITY
            | call::method::DISCORD_CLEAR_ACTIVITY
            | call::method::DISCORD_MARK_READ
            | call::method::DISCORD_SET_MUTE
            | call::method::DISCORD_OPEN_ROOM
            | call::method::UI_OPEN_PROFILE
            | call::method::UI_OPEN_ROLE_SETTINGS
            | call::method::UI_OPEN_BESIDE
            | call::method::UI_CLOSE_BESIDE
            | call::method::UI_SWAP_BESIDE
            | call::method::DISCORD_START_REPLY
            | call::method::DISCORD_START_EDIT
            | call::method::DISCORD_REACTORS
            | call::method::DISCORD_PAUSE_INVITES
            | call::method::DISCORD_ADD_EMOJI
            | call::method::DISCORD_ADD_STICKER
            | call::method::DISCORD_INVITE
            | call::method::DISCORD_MODERATE
            | call::method::UI_OPEN_INVITE
            | call::method::AUDIO_PLAY
            | call::method::AUDIO_LOAD
            | call::method::AUDIO_SPEAK
            | call::method::FILES_SAVE
            | call::method::FILES_OPEN
            | call::method::MESSAGES_ATTACH
            | call::method::ACTIVITY_SET
            | call::method::ACTIVITY_CLEAR
            | call::method::PROFILE_SET
            | call::method::MESSAGES_SEARCH
            | call::method::DRAFTS_LIST
            | call::method::ACCOUNT_SESSIONS
            | call::method::RELATIONSHIPS_AFFINITIES
            | call::method::MICROPHONE_START
            | call::method::MICROPHONE_STOP
            | call::method::MESSAGES_VOICE
            | call::method::PEOPLE_BADGES
            | call::method::SERVERS_DETAILS
            | call::method::MESSAGES_RETAIN_STYLE
            | call::method::SETTINGS_SET
            | call::method::SERVERS_LIST
            | call::method::SERVERS_FOLDERS
            | call::method::SERVERS_ARRANGE
            | call::method::PEOPLE_FRIENDS
            | call::method::PEOPLE_BLOCKED
            | call::method::PEOPLE_PROFILE
            | call::method::GIFS_FAVOURITES
            | call::method::VOICE_SETTINGS
            | call::method::VOICE_SET
            | call::method::VOICE_JOIN
            | call::method::VOICE_LEAVE
            | call::method::MICROPHONE_PLAY
    ) || call::method::SPOTIFY.contains(&method)
        || super::more_calls::is_method(method)
}

/// The capability a call the application carries out needs, when it needs one.
pub(super) fn app_capability(call: &AppCall) -> Option<Capability> {
    match call {
        AppCall::More(call) => call.capability(),
        AppCall::Send { .. }
        | AppCall::Edit { .. }
        | AppCall::Delete { .. }
        | AppCall::React { .. } => Some(Capability::MessagesSend),
        AppCall::Notify { .. } => Some(Capability::Notifications),
        AppCall::Copy { .. } => Some(Capability::ClipboardWrite),
        AppCall::Open { .. } => Some(Capability::OpenApp),
        AppCall::SetStatus { .. }
        | AppCall::SetCustomStatus { .. }
        | AppCall::SetActivity { .. } => Some(Capability::PresenceWrite),
        AppCall::MarkRead { .. } | AppCall::SetMute { .. } => Some(Capability::NotificationsManage),
        // Who reacted to a message is what people said, read the way the
        // history and the message calls read it.
        AppCall::Reactors { .. } => Some(Capability::MessagesRead),
        AppCall::PauseInvites { .. }
        | AppCall::AddEmoji { .. }
        | AppCall::AddSticker { .. }
        | AppCall::Moderate(_) => Some(Capability::ServersManage),
        AppCall::PlaySound { .. } | AppCall::LoadSound { .. } | AppCall::PlayLoaded { .. } => {
            Some(Capability::AudioPlay)
        }
        AppCall::Speak { .. } => Some(Capability::AudioSpeak),
        AppCall::SaveFile { .. } => Some(Capability::FilesSave),
        AppCall::OpenFile(_) => Some(Capability::FilesOpen),
        AppCall::SetPluginActivity { .. } => Some(Capability::ActivitySet),
        AppCall::SetProfile(_) => Some(Capability::ProfileWrite),
        AppCall::Search(_) => Some(Capability::MessagesSearch),
        AppCall::Drafts => Some(Capability::DraftsRead),
        AppCall::Sessions => Some(Capability::AccountSessions),
        AppCall::Affinities(_) => Some(Capability::RelationshipsRead),
        AppCall::Record { .. } | AppCall::RecordStop => Some(Capability::Microphone),
        AppCall::SendVoice { .. } => Some(Capability::MessagesSend),
        AppCall::Messages { .. } => Some(Capability::MessagesRead),
        AppCall::Badges { .. } => Some(Capability::PeopleRead),
        AppCall::MediaFetch { .. } => Some(Capability::MediaRead),
        AppCall::ServerDetails { .. } | AppCall::Invite { .. } => Some(Capability::ServersRead),
        AppCall::RetainStyle(_) => Some(Capability::MessagesRetain),
        // Its own settings, which the manifest declared.
        AppCall::SetSetting { .. } => None,
        AppCall::Servers | AppCall::Folders => Some(Capability::ServersRead),
        AppCall::Arrange(_) => Some(Capability::ServersArrange),
        AppCall::Profile { .. } => Some(Capability::PeopleRead),
        AppCall::Relations { .. } => Some(Capability::PeopleRead),
        AppCall::FavouriteGifs => Some(Capability::MediaRead),
        AppCall::Spotify(_) => Some(Capability::SpotifyControl),
        AppCall::VoiceSettings => Some(Capability::VoiceRead),
        AppCall::VoiceSet(_) | AppCall::VoiceJoin { .. } | AppCall::VoiceLeave => {
            Some(Capability::VoiceControl)
        }
        AppCall::PlayRecording { .. } => Some(Capability::Microphone),
        // Navigation and the composer need no capability; the plan gives them
        // a recent gesture instead, and the composer is the person's own text.
        AppCall::JumpTo { .. }
        | AppCall::GetDraft { .. }
        | AppCall::SetDraft { .. }
        | AppCall::Insert { .. }
        | AppCall::OpenRoom { .. }
        | AppCall::OpenProfile { .. }
        | AppCall::OpenRoleSettings { .. }
        | AppCall::OpenBeside { .. }
        | AppCall::OpenInvite { .. }
        | AppCall::CloseBeside
        | AppCall::SwapBeside
        | AppCall::StartReply { .. }
        | AppCall::StartEdit { .. } => None,
    }
}

/// Another capability that does as well as [`app_capability`]'s.
pub(super) fn app_also_allowed_by(call: &AppCall) -> Option<Capability> {
    match call {
        AppCall::More(call) => call.also_allowed_by(),
        _ => None,
    }
}

/// The capability a call needs the person's answer to the first time,
/// beyond what its manifest declares: the camera turned on, by
/// `voice.set_camera`, by `voice.join`'s `video` or as a stream, and a
/// screen or window shared. The call waits for the answer in the dialog the
/// powerful tier's first use opens.
pub(super) fn app_asks_first(call: &AppCall) -> Option<Capability> {
    match call {
        AppCall::More(call) => call.asks_first(),
        AppCall::VoiceJoin { video: true, .. } => Some(Capability::VoiceCamera),
        _ => None,
    }
}

/// Whether a call stands behind a person's own gesture.
///
/// §9.1: opening a room, jumping to a message, starting a reply, starting an
/// edit and writing into the composer need no capability, and they do need a click of the person's
/// behind them: a plugin must not move the window or put text in front of
/// someone who is not there. So does handing a URL to the system, because that
/// is the one call that can start another program, and writing the clipboard,
/// which §9.1 gives `clipboard.write` "on a user gesture": a plugin must not
/// swap what the person copied while they weren't looking.
pub(super) fn needs_gesture(call: &AppCall) -> bool {
    if let AppCall::More(call) = call {
        return call.needs_gesture();
    }
    matches!(
        call,
        AppCall::OpenRoom { .. }
            | AppCall::OpenProfile { .. }
            | AppCall::OpenRoleSettings { .. }
            | AppCall::OpenBeside { .. }
            | AppCall::SwapBeside
            | AppCall::VoiceJoin { .. }
            | AppCall::OpenInvite { .. }
            | AppCall::JumpTo { .. }
            | AppCall::StartReply { .. }
            | AppCall::StartEdit { .. }
            | AppCall::Insert { .. }
            | AppCall::SetDraft { .. }
            | AppCall::Copy { .. }
            | AppCall::Open { .. }
            | AppCall::SaveFile { .. }
            | AppCall::OpenFile(_)
    )
}

/// The name `files.save` suggests, or why it can't be one: a file name of one
/// line, never a path, never hidden, and at most
/// [`limits::MAX_SAVED_FILE_NAME_CHARS`] characters.
pub(super) fn saved_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name == "." || name == ".." {
        return Err("`files.save` needs a file name to suggest".to_owned());
    }
    if name.chars().count() > limits::MAX_SAVED_FILE_NAME_CHARS {
        return Err(format!(
            "a file name `files.save` suggests is at most {} characters",
            limits::MAX_SAVED_FILE_NAME_CHARS
        ));
    }
    if name.contains(['/', '\\', ':', '\0']) || name.starts_with('.') {
        return Err(format!(
            "`{name}` isn't a file name: `files.save` suggests a name, and the person picks \
             the folder"
        ));
    }
    yapfast_plugin_api::text::check(name).map_err(|why| format!("its file name: {why}"))?;
    Ok(name.to_owned())
}

/// Whether an `open.app` call stays inside the schemes its manifest allows.
///
/// §9.1 gives `open.app` the web, and a manifest lists under
/// `permissions.schemes` any other scheme it may hand to the system. Without
/// this, a plugin that declares only `open.app` could launch any registered
/// handler — a file manager, an SSH client, an IDE's deep link — and a
/// background event is enough to do it, since a gesture is now required too.
pub(super) fn opened_scheme_allowed(
    permissions: &yapfast_plugin_api::capability::Permissions,
    call: &AppCall,
) -> Result<(), String> {
    let AppCall::Open { url } = call else {
        return Ok(());
    };
    let scheme = url
        .split([':', '/'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if matches!(scheme.as_str(), "http" | "https") {
        return Ok(());
    }
    if permissions
        .schemes
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(&scheme))
    {
        return Ok(());
    }
    Err(format!(
        "a `{scheme}:` address, which this plugin's manifest doesn't list: `open.app` opens \
         the web, and a manifest lists any other scheme under `permissions.schemes`"
    ))
}
