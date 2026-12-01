//! Soundboard in a Discord server's settings: listing the server's sounds,
//! uploading new MP3/OGG sounds, editing their name, volume and emoji, and
//! deleting them. Members with Manage Expressions may change any sound; those
//! with Create Expressions may upload and change their own.

use super::*;
use crate::chat::{GuildSettings, PickedSound, ServerSound, SoundAction, SoundForm};

/// Soundboard slots by boost tier (levels 0 to 3).
pub const SOUNDBOARD_SLOTS: [usize; 4] = [8, 24, 36, 48];
pub const SOUND_NAME_LIMIT: usize = 32;
const SOUND_EMOJI_LIMIT: usize = 32;

/// Something done on Soundboard in Server Settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SoundInput {
    Upload,
    Edit(String),
    Name(String),
    Volume(u8),
    Emoji(String),
    PickFile(PathBuf),
    Save,
    /// Closes the open dialog: Delete's question, else the form.
    Cancel,
    /// The X on a sound's row: asks first, as Discord's client does.
    Delete(String),
    /// Delete in that question.
    ConfirmDelete,
}

/// The Upload / Edit Sound form while it's open.
#[derive(Clone, Debug, Default)]
pub struct SoundDraft {
    /// The sound being edited; `None` when uploading a new one.
    pub editing: Option<String>,
    /// Preserved custom emoji id when editing without changing the emoji text.
    pub emoji_id: Option<String>,
    pub form: SoundForm,
    pub file: Option<PickedSound>,
    pub file_name: String,
    pub reading: Option<PathBuf>,
    pub saving: bool,
    pub error: Option<String>,
}

impl SoundDraft {
    /// Ready to send: name is 2 to 32 characters, not reading/saving, and a
    /// new upload has a validated audio file.
    pub fn ready(&self) -> bool {
        let name = self.form.name.trim().chars().count();
        !self.saving
            && self.reading.is_none()
            && (2..=SOUND_NAME_LIMIT).contains(&name)
            && (self.editing.is_some() || self.file.is_some())
    }
}

/// Soundboard settings page, as Discord sent its sounds.
#[derive(Clone, Debug)]
pub struct SoundboardPage {
    pub sounds: Vec<ServerSound>,
    pub settings: GuildSettings,
    pub draft: Option<SoundDraft>,
    /// The sound Delete asks about, by id.
    pub confirm: Option<String>,
    pending: usize,
}

impl SoundboardPage {
    pub fn new(sounds: Vec<ServerSound>, settings: GuildSettings) -> Self {
        Self {
            sounds,
            settings,
            draft: None,
            confirm: None,
            pending: 0,
        }
    }

    pub fn slots(&self) -> usize {
        SOUNDBOARD_SLOTS[usize::from(self.settings.premium_tier.min(3))]
    }

    pub fn free(&self) -> usize {
        self.slots().saturating_sub(self.sounds.len())
    }

    pub fn full(&self) -> bool {
        self.free() == 0
    }

    pub fn sound(&self, id: &str) -> Option<&ServerSound> {
        self.sounds.iter().find(|sound| sound.id == id)
    }

    fn answered(&mut self, sounds: Option<Vec<ServerSound>>) {
        self.pending = self.pending.saturating_sub(1);
        if let Some(sounds) = sounds.filter(|_| self.pending == 0) {
            self.sounds = sounds;
        }
    }
}

impl Application {
    fn soundboard_page(&mut self) -> Option<&mut SoundboardPage> {
        match self.state.server_settings.as_mut()?.page.as_mut()? {
            Page::Soundboard(page) => Some(page),
            _ => None,
        }
    }

    pub(in crate::application) fn soundboard_input(&mut self, input: SoundInput) -> Vec<Effect> {
        let Some(server) = self.settings_server() else {
            return vec![];
        };
        let rules = self.expression_rules(&server);
        let (manage, create) = (rules.manage, rules.create);
        let me = self.state.discord_user.clone();
        let may_change = |owner: Option<&str>| {
            manage || (create && me.as_deref().is_some() && owner == me.as_deref())
        };
        let Some(page) = self.soundboard_page() else {
            return vec![];
        };
        let owner = |page: &SoundboardPage, id: &str| {
            page.sounds
                .iter()
                .find(|sound| sound.id == id)
                .map(|sound| sound.user_id.clone())
        };
        let saving = page.draft.as_ref().is_some_and(|draft| draft.saving);
        let action = match input {
            SoundInput::Upload => {
                if (manage || create) && !page.full() && !saving {
                    page.draft = Some(SoundDraft::default());
                }
                return vec![];
            }
            SoundInput::Edit(id) => {
                let may = owner(page, &id).is_some_and(|owner| may_change(owner.as_deref()));
                let sound = page.sounds.iter().find(|sound| sound.id == id);
                if let Some(sound) = sound.filter(|_| may && !saving) {
                    page.draft = Some(SoundDraft {
                        editing: Some(id),
                        emoji_id: sound.emoji_id.clone(),
                        form: sound.form.clone(),
                        ..SoundDraft::default()
                    });
                }
                return vec![];
            }
            SoundInput::Name(text) => {
                if let Some(draft) = page.draft.as_mut().filter(|draft| !draft.saving) {
                    draft.form.name = text.chars().take(SOUND_NAME_LIMIT).collect();
                    draft.error = None;
                }
                return vec![];
            }
            SoundInput::Volume(pct) => {
                if let Some(draft) = page.draft.as_mut().filter(|draft| !draft.saving) {
                    draft.form.volume_pct = pct.min(100);
                    draft.error = None;
                }
                return vec![];
            }
            SoundInput::Emoji(text) => {
                if let Some(draft) = page.draft.as_mut().filter(|draft| !draft.saving) {
                    let trimmed: String = text.trim().chars().take(SOUND_EMOJI_LIMIT).collect();
                    draft.emoji_id = None;
                    draft.form.emoji_name = (!trimmed.is_empty()).then_some(trimmed);
                    draft.error = None;
                }
                return vec![];
            }
            SoundInput::PickFile(path) => {
                if let Some(draft) = page
                    .draft
                    .as_mut()
                    .filter(|draft| !draft.saving && draft.editing.is_none())
                {
                    draft.reading = Some(path.clone());
                    draft.error = None;
                    return vec![Effect::Backend(Command::Discord(
                        DiscordCommand::ServerSoundFile { path },
                    ))];
                }
                return vec![];
            }
            SoundInput::Cancel => {
                if page.confirm.is_some() {
                    page.confirm = None;
                } else if !saving {
                    page.draft = None;
                }
                return vec![];
            }
            SoundInput::Save => {
                let Some(draft) = page.draft.as_mut().filter(|draft| draft.ready()) else {
                    return vec![];
                };
                draft.saving = true;
                draft.error = None;
                let form = SoundForm {
                    name: draft.form.name.trim().to_owned(),
                    volume_pct: draft.form.volume_pct.min(100),
                    emoji_name: draft
                        .form
                        .emoji_name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned),
                };
                match (&draft.editing, &draft.file) {
                    (Some(id), _) => SoundAction::Edit {
                        id: id.clone(),
                        emoji_id: if form.emoji_name.is_some() {
                            draft.emoji_id.clone()
                        } else {
                            None
                        },
                        form,
                    },
                    (None, Some(file)) => SoundAction::Upload {
                        form,
                        file: file.clone(),
                    },
                    (None, None) => return vec![],
                }
            }
            SoundInput::Delete(id) => {
                if owner(page, &id).is_some_and(|owner| may_change(owner.as_deref())) {
                    page.confirm = Some(id);
                }
                return vec![];
            }
            SoundInput::ConfirmDelete => {
                let Some(id) = page.confirm.take() else {
                    return vec![];
                };
                if !owner(page, &id).is_some_and(|owner| may_change(owner.as_deref())) {
                    return vec![];
                }
                page.sounds.retain(|sound| sound.id != id);
                SoundAction::Delete(id)
            }
        };
        page.pending += 1;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SoundboardAdmin {
                server,
                action: Box::new(action),
            },
        ))]
    }

    pub(in crate::application) fn server_sound_file(
        &mut self,
        path: PathBuf,
        result: Result<PickedSound, String>,
    ) {
        let Some(page) = self.soundboard_page() else {
            return;
        };
        let Some(draft) = page
            .draft
            .as_mut()
            .filter(|draft| draft.reading.as_ref() == Some(&path))
        else {
            return;
        };
        draft.reading = None;
        match result {
            Ok(sound) => {
                let file_name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if draft.form.name.trim().is_empty()
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                {
                    draft.form.name = stem.chars().take(SOUND_NAME_LIMIT).collect();
                }
                draft.file_name = file_name;
                draft.file = Some(sound);
                draft.error = None;
            }
            Err(error) => {
                draft.error = Some(error);
            }
        }
    }

    pub(in crate::application) fn soundboard_changed(
        &mut self,
        server: String,
        form: bool,
        result: Result<(), String>,
        sounds: Option<Vec<ServerSound>>,
    ) {
        if self.settings_server().as_deref() != Some(&server) {
            return;
        }
        let mut error = None;
        let Some(page) = self.soundboard_page() else {
            return;
        };
        page.answered(sounds);
        match (form, result) {
            (true, Ok(())) => page.draft = None,
            (true, Err(why)) => {
                if let Some(draft) = &mut page.draft {
                    draft.saving = false;
                    draft.error = Some(why);
                }
            }
            (false, Ok(())) => {}
            (false, Err(why)) => error = Some(why),
        }
        if let Some(why) = error
            && let Some(settings) = &mut self.state.server_settings
        {
            settings.error = Some(why);
        }
    }
}
