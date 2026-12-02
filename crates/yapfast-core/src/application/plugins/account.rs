//! A plugin's calls about the account itself that Discord or Spotify answer:
//! its own activity, the profile, a search, the signed-in devices and the
//! linked Spotify. Each becomes a [`DiscordCommand::PluginAsk`] and its answer
//! comes back as [`Event::PluginAnswered`]; the drafts are read here and now.
//!
//! [`DiscordCommand::PluginAsk`]: crate::chat::DiscordCommand::PluginAsk

use super::*;
use crate::chat::{DiscordCommand, PluginAsk};
use crate::plugins::state::AppCall;
use yapfast_plugin_api::account::SpotifyAction;

/// The activity a plugin shows on the account, for the window to say so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityShown {
    pub plugin: PluginId,
    /// The plugin's name.
    pub by: String,
    /// The activity's own name.
    pub name: String,
}

/// A plugin recording the microphone, as the red bar names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingShown {
    pub plugin: PluginId,
    /// The plugin's name.
    pub by: String,
    /// When it started, in Unix milliseconds, for the bar's clock.
    pub since_ms: u64,
}

/// Whether a call is answered once Discord or Spotify has, rather than now.
pub(super) fn answered_later(request: &AppCall) -> bool {
    matches!(request, AppCall::More(call) if call.answered_later())
        || matches!(
            request,
            AppCall::SetPluginActivity { .. }
                | AppCall::SetProfile(_)
                | AppCall::Search(_)
                | AppCall::Sessions
                | AppCall::Affinities(_)
                | AppCall::Spotify(_)
                | AppCall::SendVoice { .. }
                | AppCall::Messages { .. }
                | AppCall::Badges { .. }
                | AppCall::MediaFetch { .. }
                | AppCall::ServerDetails { .. }
                | AppCall::FavouriteGifs
                | AppCall::Servers
                | AppCall::Profile { .. }
                | AppCall::Relations { .. }
                | AppCall::Invite { .. }
                | AppCall::Arrange(_)
                | AppCall::Moderate(_)
        )
}

impl Application {
    /// Hands a call Discord or Spotify answers to the account's session, or
    /// answers now why it can't go.
    pub(super) fn plugins_ask(
        &mut self,
        plugin: PluginId,
        call: u64,
        request: AppCall,
    ) -> Vec<AppEffect> {
        let mut effects = Vec::new();
        let ask = match request {
            AppCall::SetPluginActivity { activity } => {
                self.state.plugin_activity = activity.as_ref().map(|activity| ActivityShown {
                    plugin: plugin.clone(),
                    by: self
                        .state
                        .plugins
                        .as_ref()
                        .and_then(|plugins| plugins.name(&plugin))
                        .unwrap_or_else(|| plugin.to_string()),
                    name: activity.name.trim().to_owned(),
                });
                Some(PluginAsk::Activity(activity))
            }
            AppCall::SetProfile(profile) => {
                // The custom status goes the way the person's own does; the
                // bio and the pronouns are one PATCH of the profile.
                if let Some(status) = profile.custom_status {
                    match self.plugin_status(status.emoji, status.text, None) {
                        Ok(status) => effects.extend(status),
                        Err(message) => {
                            self.plugins_reply(&plugin, call, HostReturn::Error { message });
                            return Vec::new();
                        }
                    }
                }
                if profile.bio.is_none() && profile.pronouns.is_none() {
                    self.plugins_reply(&plugin, call, HostReturn::Ok(Value::Bool(true)));
                    return effects;
                }
                Some(PluginAsk::Profile {
                    bio: profile.bio,
                    pronouns: profile.pronouns,
                })
            }
            AppCall::Search(request) => Some(PluginAsk::Search(request)),
            AppCall::Sessions => Some(PluginAsk::Sessions),
            AppCall::Affinities(request) => Some(PluginAsk::Affinities(request)),
            AppCall::Badges { person, server } => Some(PluginAsk::Badges { person, server }),
            AppCall::MediaFetch { url } => Some(PluginAsk::Media { url }),
            AppCall::ServerDetails { server } => Some(PluginAsk::ServerDetails { server }),
            AppCall::FavouriteGifs => Some(PluginAsk::FavouriteGifs),
            AppCall::Servers => Some(PluginAsk::Servers),
            AppCall::Moderate(asked) => match moderation(asked) {
                Ok(asked) => Some(PluginAsk::Moderate(asked)),
                Err(message) => {
                    self.plugins_reply(&plugin, call, HostReturn::Error { message });
                    return Vec::new();
                }
            },
            AppCall::Arrange(entries) => match self.plugin_arrangement(entries) {
                Ok(entries) => Some(PluginAsk::Arrange(entries)),
                Err(message) => {
                    self.plugins_reply(&plugin, call, HostReturn::Error { message });
                    return Vec::new();
                }
            },
            AppCall::Invite { code } => match invite_code(&code) {
                Some(code) => Some(PluginAsk::Invite { code }),
                None => {
                    self.plugins_reply(
                        &plugin,
                        call,
                        HostReturn::Error {
                            message: format!("`{code}` isn't an invite's code or link"),
                        },
                    );
                    return Vec::new();
                }
            },
            AppCall::Profile { person, server } => {
                let bare = person.strip_prefix("discord:").unwrap_or(&person);
                let activities = self
                    .members_made()
                    .and_then(|members| members.iter().find(|member| member.id == bare))
                    .map(|member| member.activities.clone())
                    .unwrap_or_default();
                Some(PluginAsk::PersonProfile {
                    person,
                    server,
                    activities,
                })
            }
            AppCall::Relations { blocked } => Some(PluginAsk::Relations { blocked }),
            AppCall::Messages {
                room,
                message,
                before,
                after,
                limit,
            } => Some(PluginAsk::Messages {
                room,
                message,
                before,
                after,
                limit,
            }),
            AppCall::SendVoice {
                room,
                path,
                duration_ms,
                waveform,
            } => Some(PluginAsk::Voice {
                room,
                path,
                duration_ms,
                waveform,
            }),
            // Listening along is the application's own, as a click on the
            // card: Discord's checks and its dialog included.
            AppCall::Spotify(SpotifyAction::ListenAlong { user }) => {
                // A person by Discord's bare id, as plugins name them; the
                // internal `discord:` form is taken too.
                let user = user.strip_prefix("discord:").unwrap_or(&user);
                let answer = match self.listen_along_for(user) {
                    Ok(started) => {
                        effects.extend(started);
                        HostReturn::Ok(Value::Bool(true))
                    }
                    Err(why) => HostReturn::Error {
                        message: why.to_owned(),
                    },
                };
                self.plugins_reply(&plugin, call, answer);
                return effects;
            }
            AppCall::Spotify(SpotifyAction::StopListenAlong) => {
                effects.extend(self.stop_listen_along());
                self.plugins_reply(&plugin, call, HostReturn::Ok(Value::Bool(true)));
                return effects;
            }
            AppCall::Spotify(action) => Some(PluginAsk::Spotify(action)),
            AppCall::More(call) if call.answered_later() => Some(PluginAsk::More(call)),
            other => {
                let (more, answer) = self.plugins_call(&plugin, other);
                self.plugins_reply(&plugin, call, answer);
                return more;
            }
        };
        if let Err(message) = self.ready_for_discord() {
            self.plugins_reply(&plugin, call, HostReturn::Error { message });
            return effects;
        }
        if let Some(ask) = ask {
            effects.push(AppEffect::Backend(Command::Discord(
                DiscordCommand::PluginAsk {
                    plugin: plugin.to_string(),
                    call,
                    ask: Box::new(ask),
                },
            )));
        }
        effects
    }

    /// Starts a plugin's recording, which answers its call when it ends: one
    /// at a time, from the microphone chosen for calls, with the red bar up
    /// while it runs.
    pub(super) fn plugins_record(
        &mut self,
        plugin: PluginId,
        call: u64,
        format: yapfast_plugin_api::call::RecordingFormat,
        max_seconds: Option<u32>,
    ) -> Vec<AppEffect> {
        if let Some(shown) = &self.state.plugin_recording {
            let message = format!("{} is recording the microphone already", shown.by);
            self.plugins_reply(&plugin, call, HostReturn::Error { message });
            return Vec::new();
        }
        let Some(plugins) = self.state.plugins.as_mut() else {
            return Vec::new();
        };
        let folder = crate::plugins::recorder::folder(plugins.attach_dir());
        let Some(answerer) = plugins.answerer() else {
            return Vec::new();
        };
        match crate::plugins::recorder::start(
            plugin.clone(),
            call,
            format,
            max_seconds,
            self.state.voice.microphone.clone(),
            &folder,
            answerer,
        ) {
            Ok(recording) => {
                self.state.plugin_recording = Some(RecordingShown {
                    by: self.plugin_name(&plugin),
                    plugin,
                    since_ms: crate::clock::now_ms(),
                });
                self.plugin_recorder = Some(recording);
                vec![AppEffect::Plugin(Effect::Recording)]
            }
            Err(error) => {
                self.plugins_reply(
                    &plugin,
                    call,
                    HostReturn::Error {
                        message: format!("{error:#}"),
                    },
                );
                Vec::new()
            }
        }
    }

    /// A recording ended, or its plugin stopped: the bar goes.
    pub(super) fn plugins_recording_ended(&mut self, plugin: &PluginId) -> Vec<AppEffect> {
        if let Some(recording) = &self.plugin_recorder
            && recording.plugin == *plugin
        {
            recording.stop_for_plugin();
            self.plugin_recorder = None;
        }
        if self
            .state
            .plugin_recording
            .as_ref()
            .is_some_and(|shown| shown.plugin == *plugin)
        {
            self.state.plugin_recording = None;
            return vec![AppEffect::Plugin(Effect::Recording)];
        }
        Vec::new()
    }

    /// Takes a plugin's activity off the account, when it is turned off or
    /// suspended: nobody answers for an activity it no longer runs.
    pub(super) fn plugins_activity_gone(&mut self, plugin: &PluginId) -> Option<AppEffect> {
        if self
            .state
            .plugin_activity
            .as_ref()
            .is_none_or(|shown| shown.plugin != *plugin)
        {
            return None;
        }
        self.state.plugin_activity = None;
        self.ready_for_discord().ok()?;
        // No call waits on this, so the answer goes to no plugin.
        Some(AppEffect::Backend(Command::Discord(
            DiscordCommand::PluginAsk {
                plugin: String::new(),
                call: 0,
                ask: Box::new(PluginAsk::Activity(None)),
            },
        )))
    }

    /// Answers one of a plugin's calls.
    pub(super) fn plugins_reply(&mut self, plugin: &PluginId, call: u64, answer: HostReturn) {
        if let Some(plugins) = self.state.plugins.as_mut() {
            plugins.answer_call(plugin, call, answer);
        }
    }

    /// Discord or Spotify answered a plugin's ask.
    pub(in crate::application) fn plugins_answered(
        &mut self,
        plugin: &str,
        call: u64,
        answer: HostReturn,
    ) {
        let Ok(plugin) = PluginId::parse(plugin) else {
            return;
        };
        // An activity Discord didn't take isn't one the account shows.
        if matches!(answer, HostReturn::Error { .. })
            && self
                .state
                .plugin_activity
                .as_ref()
                .is_some_and(|shown| shown.plugin == plugin)
        {
            self.state.plugin_activity = None;
        }
        self.plugins_reply(&plugin, call, answer);
    }

    /// What the linked Spotify plays changed: the plugins subscribed to
    /// `spotify_state` hear it, and nothing is built while none is.
    pub(in crate::application) fn plugins_spotify_shared(&mut self, now: Value) {
        let wanted = self
            .state
            .plugins
            .as_ref()
            .is_some_and(|plugins| plugins.subscribes(EventKind::SpotifyState));
        if !wanted {
            return;
        }
        self.plugins_observe(envelope(
            EventKind::SpotifyState,
            PluginNetwork::Discord,
            None,
            None,
            true,
            now,
        ));
    }

    /// The drafts the person left unsent, for `drafts.list`.
    pub(super) fn plugins_drafts(&self) -> HostReturn {
        let drafts: Vec<yapfast_plugin_api::account::DraftView> = self
            .state
            .drafts
            .iter()
            .filter(|(_, body)| !body.trim().is_empty())
            .map(|(room, body)| yapfast_plugin_api::account::DraftView {
                room: room.clone(),
                body: body.clone(),
            })
            .collect();
        match serde_json::to_value(drafts) {
            Ok(value) => HostReturn::Ok(value),
            Err(error) => HostReturn::Error {
                message: error.to_string(),
            },
        }
    }
}

/// An invite's code from what a plugin gave: the code, or a link or words
/// holding one, as Join a Server reads them.
pub(super) fn invite_code(given: &str) -> Option<String> {
    #[cfg(feature = "discord")]
    {
        yapfast_discord::invite::typed_code(given.trim()).map(str::to_owned)
    }
    #[cfg(not(feature = "discord"))]
    {
        let code = given.trim();
        (!code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
            .then(|| code.to_owned())
    }
}

impl Application {
    /// The rail's Discord servers as Discord's settings keep them, for
    /// `servers.folders`: each folder with its servers, in its first server's
    /// place, and the rest one by one.
    pub(in crate::application) fn plugin_rail_entries(
        &self,
    ) -> Vec<yapfast_plugin_api::call::RailEntry> {
        let mut entries: Vec<(Option<&crate::chat::ServerFolder>, Vec<String>)> = Vec::new();
        for server in self.state.servers.iter().filter(|server| server.discord) {
            // The server as `servers.list` names it, the bare guild.
            let id = yapfast_plugin_api::shapes::server(&server.id).to_owned();
            match (&server.folder, entries.last_mut()) {
                (Some(folder), Some((Some(last), servers))) if last.id == folder.id => {
                    servers.push(id);
                }
                (folder, _) => entries.push((folder.as_ref(), vec![id])),
            }
        }
        entries
            .into_iter()
            .map(|(folder, servers)| yapfast_plugin_api::call::RailEntry {
                folder: folder.map(|folder| yapfast_plugin_api::call::FolderView {
                    id: Some(folder.id.clone()),
                    name: folder.name.clone(),
                    colour: folder.color.map(|rgb| format!("#{rgb:06x}")),
                    open: Some(self.state.open_folders.contains(&folder.id)),
                }),
                servers,
            })
            .collect()
    }

    /// A plugin's server list, checked for Discord: each server one the
    /// account is in, named once; each folder's id one Discord's would be,
    /// or a new one for a folder without; a name of a line, a colour that
    /// is one. A server the plugin left out keeps a place of its own at the
    /// end, so no server leaves the list.
    pub(super) fn plugin_arrangement(
        &self,
        entries: Vec<yapfast_plugin_api::call::RailEntry>,
    ) -> Result<Vec<crate::chat::ArrangedEntry>, String> {
        let joined: Vec<&str> = self
            .state
            .servers
            .iter()
            .filter(|server| server.discord)
            .filter_map(|server| crate::discord::parse_server(&server.id))
            .collect();
        if joined.is_empty() {
            return Err("the account has no Discord servers to arrange".to_owned());
        }
        let taken: Vec<u64> = self
            .state
            .servers
            .iter()
            .filter_map(|server| server.folder.as_ref())
            .filter_map(|folder| crate::discord::parse_folder(&folder.id)?.parse().ok())
            .collect();
        let mut fresh = 1u64 + (crate::clock::now_ms() % 4_000_000_000);
        let mut placed: Vec<String> = Vec::new();
        let mut arranged = Vec::new();
        for entry in entries {
            let mut servers = Vec::new();
            for server in &entry.servers {
                let guild = crate::discord::parse_server(server).unwrap_or(server);
                if !joined.contains(&guild) {
                    return Err(format!("the account isn't in a server `{server}`"));
                }
                if placed.iter().any(|known| known == guild) {
                    return Err(format!("`{server}` is in the list twice"));
                }
                placed.push(guild.to_owned());
                servers.push(guild.to_owned());
            }
            if servers.is_empty() {
                continue;
            }
            let Some(folder) = entry.folder else {
                for server in servers {
                    arranged.push(crate::chat::ArrangedEntry {
                        servers: vec![server],
                        ..Default::default()
                    });
                }
                continue;
            };
            let id = match folder.id.as_deref() {
                Some(id) => crate::discord::parse_folder(id)
                    .unwrap_or(id)
                    .parse::<i64>()
                    .map_err(|_| format!("`{id}` isn't a folder's id"))?
                    .to_string(),
                None => {
                    while taken.contains(&fresh) {
                        fresh += 1;
                    }
                    fresh += 1;
                    (fresh - 1).to_string()
                }
            };
            let name = folder
                .name
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty());
            if let Some(name) = &name {
                if name.chars().count() > yapfast_plugin_api::call::ArrangeServers::NAME_CHARS {
                    return Err(format!(
                        "a folder's name is at most {} characters",
                        yapfast_plugin_api::call::ArrangeServers::NAME_CHARS
                    ));
                }
                yapfast_plugin_api::text::check(name)
                    .map_err(|why| format!("a folder's name: {why}"))?;
            }
            yapfast_plugin_api::text::check_colour("a folder's colour", folder.colour.as_deref())?;
            arranged.push(crate::chat::ArrangedEntry {
                folder: id,
                name,
                color: folder
                    .colour
                    .as_deref()
                    .and_then(yapfast_plugin_api::text::colour),
                servers,
            });
        }
        for guild in joined {
            if !placed.iter().any(|known| known == guild) {
                arranged.push(crate::chat::ArrangedEntry {
                    servers: vec![guild.to_owned()],
                    ..Default::default()
                });
            }
        }
        Ok(arranged)
    }
}

/// A `discord.moderate` request, checked before Discord sees it: an action
/// it knows, with what that action needs, and ids bare of their `discord:`.
/// Whether the account may is Discord's to say.
pub(super) fn moderation(
    mut asked: yapfast_plugin_api::call::Moderate,
) -> Result<yapfast_plugin_api::call::Moderate, String> {
    use yapfast_plugin_api::call::Moderate;
    if !Moderate::ACTIONS.contains(&asked.action.as_str()) {
        return Err(format!(
            "`{}` isn't something discord.moderate does; it does {}",
            asked.action,
            Moderate::ACTIONS.join(", ")
        ));
    }
    let bare = |id: &str| -> Option<String> {
        let id = crate::discord::parse_server(id)
            .or_else(|| id.strip_prefix("discord:"))
            .unwrap_or(id);
        (!id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).then(|| id.to_owned())
    };
    asked.server = bare(&asked.server).ok_or("`server` isn't a Discord server's id")?;
    asked.person = bare(&asked.person).ok_or("`person` isn't a Discord member's id")?;
    match asked.action.as_str() {
        "timeout" => match asked.minutes {
            Some(minutes) if (1..=Moderate::MAX_MINUTES).contains(&minutes) => {}
            _ => {
                return Err(format!(
                    "a timeout takes `minutes`, 1 to {}",
                    Moderate::MAX_MINUTES
                ));
            }
        },
        "add_role" | "remove_role" => {
            let role = asked.role.as_deref().and_then(bare);
            asked.role = Some(role.ok_or("`role` names the role to give or take")?);
        }
        "move" => {
            let channel = asked.channel.as_deref().map(|channel| {
                crate::discord::parse_room(channel)
                    .map_or(channel, |(_, channel)| channel)
                    .to_owned()
            });
            asked.channel = Some(
                channel
                    .and_then(|channel| bare(&channel))
                    .ok_or("`channel` names the voice channel to move them to")?,
            );
        }
        _ => {}
    }
    if asked
        .delete_seconds
        .is_some_and(|seconds| seconds > Moderate::MAX_DELETE_SECONDS)
    {
        return Err(format!(
            "`delete_seconds` is at most {}",
            Moderate::MAX_DELETE_SECONDS
        ));
    }
    if asked.reason.chars().count() > Moderate::REASON_CHARS {
        return Err(format!(
            "a reason is at most {} characters",
            Moderate::REASON_CHARS
        ));
    }
    Ok(asked)
}
