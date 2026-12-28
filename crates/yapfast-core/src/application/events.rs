//! Discord scheduled events, from their own editor: making one, changing
//! one's name, description, times and place, starting and ending one in a
//! voice or stage channel, and cancelling one. [`EventEditor`] is the editor
//! while it's open; [`EventDialog`] is the event's dialog, which its link,
//! the server's Events list and the editor's save all open.

use super::*;
use crate::chat::{EventDraft, EventKind, EventPhase, EventPreview, Permission};

/// The longest name a scheduled event may have, as Discord's client takes it.
pub const EVENT_NAME_LIMIT: usize = 100;
/// The longest description a scheduled event may have.
pub const EVENT_DESCRIPTION_LIMIT: usize = 1000;
/// The longest place an event somewhere else may name.
pub const EVENT_LOCATION_LIMIT: usize = 100;

/// A field of the scheduled-event editor that holds text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventField {
    Name,
    Description,
    Location,
    StartDate,
    StartTime,
    EndDate,
    EndTime,
}

/// The scheduled-event editor, while it's open: a new event in a server or
/// one being changed, its fields as typed, and whether a save is under way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventEditor {
    /// The server, by its rail id (`discord:10`) and name.
    pub server: String,
    pub server_name: String,
    /// The event being changed, by its id; none when making one.
    pub event: Option<String>,
    /// For one being changed: the event as its dialog showed it, which its
    /// dialog shows again if the editor closes without saving.
    pub preview: Option<EventPreview>,
    pub kind: EventKind,
    /// The voice or stage channel chosen, by its room id; none for an event
    /// somewhere else.
    pub channel: Option<String>,
    pub location: String,
    pub name: String,
    pub description: String,
    /// The start and end as typed, in this machine's time zone: dates as
    /// `YYYY-MM-DD` and times as `HH:MM`.
    pub start_date: String,
    pub start_time: String,
    pub end_date: String,
    pub end_time: String,
    pub saving: bool,
    /// Cancel Event was pressed once; pressing it again cancels the event.
    pub confirming_cancel: bool,
    pub error: Option<String>,
}

/// A time in this machine's time zone as its date (`YYYY-MM-DD`) and 24-hour
/// time (`HH:MM`), from Unix seconds.
fn local_parts(seconds: u64) -> (String, String) {
    let at = chrono::DateTime::from_timestamp(i64::try_from(seconds).unwrap_or_default(), 0)
        .unwrap_or_default()
        .with_timezone(&chrono::Local);
    (
        at.format("%Y-%m-%d").to_string(),
        at.format("%H:%M").to_string(),
    )
}

/// Unix seconds for a local date (`YYYY-MM-DD`) and time (`HH:MM`); none when
/// either isn't one, or that time doesn't exist here (daylight saving time
/// skips it).
fn local_seconds(date: &str, time: &str) -> Option<u64> {
    use chrono::TimeZone;
    let date = chrono::NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok()?;
    let time = chrono::NaiveTime::parse_from_str(time.trim(), "%H:%M").ok()?;
    let at = chrono::Local
        .from_local_datetime(&date.and_time(time))
        .earliest()?;
    u64::try_from(at.timestamp()).ok()
}

/// A Unix time as Discord's ISO 8601 UTC timestamp, such as
/// `2026-12-31T19:00:00Z`.
fn iso_utc(seconds: u64) -> String {
    chrono::DateTime::from_timestamp(i64::try_from(seconds).unwrap_or_default(), 0)
        .unwrap_or_default()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

impl Application {
    /// The voice or stage channels of a Discord server that may host an event
    /// of `kind`, by their room ids and names: those this account may see and
    /// connect to, in the sidebar's order. None for an event somewhere else.
    pub fn event_channels(&self, server: &str, kind: EventKind) -> Vec<(String, String)> {
        #[cfg(feature = "discord")]
        if let Some((known, _, _)) = self.discord_place(server) {
            if kind == EventKind::External {
                return vec![];
            }
            let stage = kind == EventKind::Stage;
            let mut found: Vec<_> = known
                .voice_channels
                .iter()
                .filter(|channel| channel.stage == stage)
                .collect();
            found.sort_by_key(|channel| (channel.position, channel.id.clone()));
            return found
                .into_iter()
                .map(|channel| {
                    (
                        discord::room_id(&known.id, &channel.id),
                        channel.name.clone(),
                    )
                })
                .filter(|(room, _)| {
                    self.may(room, Permission::ViewChannel) && self.may(room, Permission::Connect)
                })
                .collect();
        }
        let _ = (server, kind);
        vec![]
    }

    /// Whether this account may change or cancel the Discord scheduled event
    /// `preview` shows: its maker, with Create Events, or anyone with Manage
    /// Events.
    pub fn may_edit_event(&self, preview: &EventPreview) -> bool {
        let server = discord::server_id(&preview.guild);
        let maker = self.state.discord_user.as_deref() == preview.creator_id.as_deref();
        (maker && self.may(&server, Permission::CreateEvents))
            || self.may(&server, Permission::ManageEvents)
    }

    /// Opens the editor for a new scheduled event in a Discord server, by its
    /// rail id, as Create Event does: starting at the next full hour for an
    /// hour, in the server's first voice channel this account may use, or its
    /// first stage channel, or somewhere else when it has neither.
    pub(super) fn open_create_event(&mut self, server: String) -> Vec<Effect> {
        if self.state.preview
            || !self.state.discord_online
            || !self.may(&server, Permission::CreateEvents)
        {
            return vec![];
        }
        let Some(server_name) = self
            .state
            .servers
            .iter()
            .find(|known| known.id == server)
            .map(|known| known.name.clone())
        else {
            return vec![];
        };
        let now = crate::clock::now_ms() / 1000;
        let start = (now / 3600 + 1) * 3600;
        let (start_date, start_time) = local_parts(start);
        let (end_date, end_time) = local_parts(start + 3600);
        let (kind, channel) = [EventKind::Voice, EventKind::Stage, EventKind::External]
            .into_iter()
            .find_map(|kind| {
                self.event_channels(&server, kind)
                    .into_iter()
                    .next()
                    .map(|(room, _)| (kind, Some(room)))
            })
            .unwrap_or((EventKind::External, None));
        self.state.event_editor = Some(EventEditor {
            server,
            server_name,
            event: None,
            preview: None,
            kind,
            channel,
            location: String::new(),
            name: String::new(),
            description: String::new(),
            start_date,
            start_time,
            end_date,
            end_time,
            saving: false,
            confirming_cancel: false,
            error: None,
        });
        vec![]
    }

    /// Opens the editor on the scheduled event the event dialog shows, as its
    /// Edit Event does; the dialog closes and comes back if the editor is
    /// closed without saving.
    pub(super) fn edit_event(&mut self) -> Vec<Effect> {
        let Some(preview) = self
            .state
            .scheduled_event
            .as_ref()
            .filter(|dialog| {
                dialog.editable && !dialog.resolving && !dialog.marking && !dialog.changing
            })
            .and_then(|dialog| dialog.preview.clone())
        else {
            return vec![];
        };
        if self.state.preview {
            return vec![];
        }
        let server = discord::server_id(&preview.guild);
        let server_name = self
            .state
            .servers
            .iter()
            .find(|known| known.id == server)
            .map(|known| known.name.clone())
            .unwrap_or_default();
        let (start_date, start_time) = local_parts(preview.starts_at);
        let (end_date, end_time) = match preview.ends_at {
            Some(ends) => local_parts(ends),
            None => (String::new(), String::new()),
        };
        self.state.event_editor = Some(EventEditor {
            server,
            server_name,
            event: Some(preview.event.clone()),
            kind: preview.kind,
            channel: preview.room.clone(),
            location: preview.location.clone().unwrap_or_default(),
            name: preview.name.clone(),
            description: preview.description.clone().unwrap_or_default(),
            start_date,
            start_time,
            end_date,
            end_time,
            preview: Some(preview),
            saving: false,
            confirming_cancel: false,
            error: None,
        });
        self.state.scheduled_event = None;
        vec![]
    }

    /// Writes in one of the editor's fields, up to its length's limit.
    pub(super) fn event_text(&mut self, field: EventField, text: String) -> Vec<Effect> {
        let Some(editor) = self
            .state
            .event_editor
            .as_mut()
            .filter(|editor| !editor.saving)
        else {
            return vec![];
        };
        let clamped: String = match field {
            EventField::Name => text.chars().take(EVENT_NAME_LIMIT).collect(),
            EventField::Description => text.chars().take(EVENT_DESCRIPTION_LIMIT).collect(),
            EventField::Location => text.chars().take(EVENT_LOCATION_LIMIT).collect(),
            EventField::StartDate | EventField::EndDate => text.chars().take(10).collect(),
            EventField::StartTime | EventField::EndTime => text.chars().take(5).collect(),
        };
        match field {
            EventField::Name => editor.name = clamped,
            EventField::Description => editor.description = clamped,
            EventField::Location => editor.location = clamped,
            EventField::StartDate => editor.start_date = clamped,
            EventField::StartTime => editor.start_time = clamped,
            EventField::EndDate => editor.end_date = clamped,
            EventField::EndTime => editor.end_time = clamped,
        }
        editor.error = None;
        editor.confirming_cancel = false;
        vec![]
    }

    /// Picks where the event happens: a voice channel, a stage channel or
    /// somewhere else. A channel that doesn't fit the kind is dropped for the
    /// first that does.
    pub(super) fn event_kind(&mut self, kind: EventKind) -> Vec<Effect> {
        let Some((server, current)) = self
            .state
            .event_editor
            .as_ref()
            .filter(|editor| !editor.saving && editor.kind != kind)
            .map(|editor| (editor.server.clone(), editor.channel.clone()))
        else {
            return vec![];
        };
        let channels = self.event_channels(&server, kind);
        let channel = current
            .filter(|room| channels.iter().any(|(known, _)| known == room))
            .or_else(|| channels.into_iter().next().map(|(room, _)| room));
        if let Some(editor) = self.state.event_editor.as_mut() {
            editor.kind = kind;
            editor.channel = channel;
            editor.error = None;
            editor.confirming_cancel = false;
        }
        vec![]
    }

    /// Picks the voice or stage channel the event happens in, by its room id,
    /// from those the editor offers for its kind.
    pub(super) fn event_channel(&mut self, room: String) -> Vec<Effect> {
        let Some((server, kind)) = self
            .state
            .event_editor
            .as_ref()
            .filter(|editor| !editor.saving)
            .map(|editor| (editor.server.clone(), editor.kind))
        else {
            return vec![];
        };
        if self
            .event_channels(&server, kind)
            .iter()
            .any(|(known, _)| *known == room)
            && let Some(editor) = self.state.event_editor.as_mut()
        {
            editor.channel = Some(room);
            editor.error = None;
            editor.confirming_cancel = false;
        }
        vec![]
    }

    /// Saves the editor's event: a new one is made and one being changed is
    /// edited at Discord, which [`Event::EventSaved`] answers. Fields
    /// Discord wouldn't take are refused here with a note in the editor.
    pub(super) fn save_event(&mut self) -> Vec<Effect> {
        let Some(editor) = self
            .state
            .event_editor
            .as_ref()
            .filter(|editor| !editor.saving)
        else {
            return vec![];
        };
        let server = editor.server.clone();
        let kind = editor.kind;
        let name = editor.name.trim().to_owned();
        let description =
            Some(editor.description.trim().to_owned()).filter(|text| !text.is_empty());
        let location = editor.location.trim().to_owned();
        let channel = editor.channel.clone();
        let start = local_seconds(&editor.start_date, &editor.start_time);
        let (end_date, end_time) = (editor.end_date.trim(), editor.end_time.trim());
        let end = if end_date.is_empty() && end_time.is_empty() {
            Some(None)
        } else {
            local_seconds(end_date, end_time).map(Some)
        };
        let problem = if name.is_empty() {
            Some("Enter an event name.")
        } else if kind != EventKind::External
            && !self
                .event_channels(&server, kind)
                .iter()
                .any(|(room, _)| Some(room) == channel.as_ref())
        {
            Some(match kind {
                EventKind::Voice => "Choose a voice channel.",
                EventKind::Stage => "Choose a stage channel.",
                EventKind::External => "",
            })
        } else if kind == EventKind::External && location.is_empty() {
            Some("Enter where the event is.")
        } else if start.is_none() {
            Some("Enter a start date like 2026-12-31 and a time like 19:00.")
        } else if end.is_none() {
            Some("Enter an end date like 2026-12-31 and a time like 21:00, or leave both empty.")
        } else if kind == EventKind::External && end == Some(None) {
            Some("An event somewhere else needs an end date and time.")
        } else if let (Some(start), Some(Some(end))) = (start, end)
            && end <= start
        {
            Some("The event must end after it starts.")
        } else {
            None
        };
        if let Some(problem) = problem {
            if let Some(editor) = self.state.event_editor.as_mut() {
                editor.error = Some(problem.to_owned());
                editor.confirming_cancel = false;
            }
            return vec![];
        }
        let Some(guild) = discord::parse_server(&server).map(str::to_owned) else {
            return vec![];
        };
        let draft = EventDraft {
            name,
            description,
            kind,
            room: (kind != EventKind::External).then_some(channel).flatten(),
            location: (kind == EventKind::External)
                .then_some(location)
                .filter(|place| !place.is_empty()),
            starts_at: iso_utc(start.unwrap_or_default()),
            ends_at: end.flatten().map(iso_utc),
        };
        let Some(editor) = self.state.event_editor.as_mut() else {
            return vec![];
        };
        editor.saving = true;
        editor.error = None;
        editor.confirming_cancel = false;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SaveEvent {
                guild,
                event: editor.event.clone(),
                draft: Box::new(draft),
            },
        ))]
    }

    /// Cancel Event, from the editor: the first press asks (the buttons change
    /// to Keep Event and Cancel Event); the second cancels the event at
    /// Discord, which [`Event::EventCanceled`] answers. A new event isn't at
    /// Discord yet, so there's nothing to cancel.
    pub(super) fn cancel_event(&mut self) -> Vec<Effect> {
        let Some(editor) = self
            .state
            .event_editor
            .as_mut()
            .filter(|editor| !editor.saving)
        else {
            return vec![];
        };
        let Some(event) = editor.event.clone() else {
            return vec![];
        };
        if !editor.confirming_cancel {
            editor.confirming_cancel = true;
            return vec![];
        }
        let Some(guild) = discord::parse_server(&editor.server).map(str::to_owned) else {
            return vec![];
        };
        editor.saving = true;
        editor.error = None;
        editor.confirming_cancel = false;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::CancelEvent { guild, event },
        ))]
    }

    /// Keep Event: the editor's Cancel Event question goes away.
    pub(super) fn keep_event(&mut self) -> Vec<Effect> {
        if let Some(editor) = self.state.event_editor.as_mut() {
            editor.confirming_cancel = false;
        }
        vec![]
    }

    /// Closes the editor without saving. One being changed comes back as its
    /// dialog showed it; a save under way keeps it open.
    pub(super) fn close_event_editor(&mut self) -> Vec<Effect> {
        let Some(preview) = self
            .state
            .event_editor
            .as_ref()
            .and_then(|editor| (!editor.saving).then(|| editor.preview.clone()).flatten())
        else {
            if self
                .state
                .event_editor
                .as_ref()
                .is_some_and(|editor| !editor.saving)
            {
                self.state.event_editor = None;
            }
            return vec![];
        };
        let editable = self.may_edit_event(&preview);
        self.state.event_editor = None;
        self.state.scheduled_event = Some(EventDialog {
            event: Some(preview.event.clone()),
            editable,
            preview: Some(preview),
            ..EventDialog::default()
        });
        vec![]
    }

    /// Starts or ends the scheduled event its dialog shows, in a voice or
    /// stage channel; [`Event::EventStatusSet`] follows.
    pub(super) fn set_event_status(&mut self, phase: EventPhase) -> Vec<Effect> {
        let Some((preview, editable)) = self.state.scheduled_event.as_ref().and_then(|dialog| {
            (dialog.editable && !dialog.changing && !dialog.marking && !dialog.resolving)
                .then(|| {
                    dialog
                        .preview
                        .clone()
                        .map(|preview| (preview, dialog.editable))
                })
                .flatten()
        }) else {
            return vec![];
        };
        let right_phase = match phase {
            EventPhase::Active => preview.scheduled(),
            EventPhase::Completed => preview.active,
        };
        if self.state.preview
            || !editable
            || preview.kind == EventKind::External
            || preview.over
            || !right_phase
        {
            return vec![];
        }
        if let Some(dialog) = self.state.scheduled_event.as_mut() {
            dialog.changing = true;
            dialog.error = None;
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SetEventStatus {
                guild: preview.guild,
                event: preview.event,
                phase,
            },
        ))]
    }

    /// Discord's answer to [`Self::save_event`]: the editor closes and the
    /// event's dialog opens on what Discord saved, or the editor says why it
    /// didn't.
    pub(super) fn event_saved(
        &mut self,
        event: Option<String>,
        result: Result<EventPreview, String>,
    ) -> Vec<Effect> {
        let mine = self
            .state
            .event_editor
            .as_ref()
            .is_some_and(|editor| editor.saving && editor.event == event);
        if !mine {
            return vec![];
        }
        match result {
            Ok(preview) => {
                let editable = self.may_edit_event(&preview);
                self.state.event_editor = None;
                self.state.scheduled_event = Some(EventDialog {
                    event: Some(preview.event.clone()),
                    editable,
                    preview: Some(preview),
                    ..EventDialog::default()
                });
            }
            Err(error) => {
                if let Some(editor) = self.state.event_editor.as_mut() {
                    editor.saving = false;
                    editor.error = Some(error);
                }
            }
        }
        vec![]
    }

    /// Discord's answer to [`Self::cancel_event`]: the editor and the event's
    /// dialog close, or the editor says why the event wasn't cancelled.
    pub(super) fn event_canceled(
        &mut self,
        event: String,
        result: Result<(), String>,
    ) -> Vec<Effect> {
        let mine =
            self.state.event_editor.as_ref().is_some_and(|editor| {
                editor.saving && editor.event.as_deref() == Some(event.as_str())
            });
        if !mine {
            return vec![];
        }
        match result {
            Ok(()) => {
                self.state.event_editor = None;
                if self
                    .state
                    .scheduled_event
                    .as_ref()
                    .is_some_and(|dialog| dialog.event.as_deref() == Some(event.as_str()))
                {
                    self.state.scheduled_event = None;
                }
            }
            Err(error) => {
                if let Some(editor) = self.state.event_editor.as_mut() {
                    editor.saving = false;
                    editor.error = Some(error);
                }
            }
        }
        vec![]
    }

    /// Discord's answer to [`Self::set_event_status`]: the dialog shows the
    /// event as Discord keeps it, or says why it didn't change.
    pub(super) fn event_status_set(
        &mut self,
        event: String,
        result: Result<EventPreview, String>,
    ) -> Vec<Effect> {
        let editable = match &result {
            Ok(preview) => self.may_edit_event(preview),
            Err(_) => false,
        };
        let Some(dialog) =
            self.state.scheduled_event.as_mut().filter(|dialog| {
                dialog.changing && dialog.event.as_deref() == Some(event.as_str())
            })
        else {
            return vec![];
        };
        dialog.changing = false;
        match result {
            Ok(preview) => {
                dialog.editable = editable;
                dialog.preview = Some(preview);
            }
            Err(error) => dialog.error = Some(error),
        }
        vec![]
    }
}
