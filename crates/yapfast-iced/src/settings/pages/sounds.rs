//! Sounds: the sound set, volumes and the user's own sound files, and
//! with Discord linked the soundboard's volume and entrance sounds.

use std::sync::Arc;

use iced::{
    Alignment, Element, Length, Task,
    widget::{self, column, container, row, text},
};
use yapfast_core::{
    application::{Action, AppState},
    ring::{Ringer, Tone},
    sounds::{Sound, SoundSet},
    themes::media::{SOUND_EXTENSIONS, SoundSlot},
};

use super::{Pref, pref, try_sound};
use crate::settings::{Card, Drop, Event as SettingsEvent, Key, MARGIN, NAV, Page, Settings};
use crate::{
    app::{App, Message},
    controls::{Kind, action, slider},
    ctx::Cx,
    custom_sounds::{self, Choice},
    form,
    pictures::Icon,
};
use yapfast_core::i18n::{later, tr};

pub(super) const SOUND_SETS: [&str; 6] = [
    later("New Kalimba"),
    later("Felt piano"),
    later("Soft marimba"),
    later("Mellow Rhodes"),
    later("Glow"),
    later("Flute"),
];

/// Each of Yapfast's sounds, in `Sound::ALL`'s order.
pub(super) const SOUND_NAMES: [&str; 20] = [
    later("Someone joins the call"),
    later("Someone leaves the call"),
    later("You leave the call"),
    later("You're moved to another call"),
    later("Muting"),
    later("Unmuting"),
    later("Deafening"),
    later("Undeafening"),
    later("Turning your camera on"),
    later("Turning your camera off"),
    later("A message"),
    later("A message in the conversation you're reading"),
    later("A mention"),
    later("Someone starts watching a stream"),
    later("Someone stops watching a stream"),
    later("Someone starts streaming"),
    later("Someone stops streaming"),
    later("Someone starts an Activity"),
    later("Push to talk activate"),
    later("Push to talk deactivate"),
];

#[derive(Default)]
pub(in crate::settings) struct Editor {
    menu: Option<SoundSlot>,
    picking: Option<(widget::Id, iced::task::Handle)>,
    error: Option<(SoundSlot, String)>,
    ring_preview: Option<Ringer>,
    /// The soundboard's volume while its slider is dragged.
    soundboard: Option<u32>,
    /// Entrance sounds: the server chosen ("All servers" first).
    entrance_server: usize,
}

#[derive(Clone, Debug)]
pub enum Event {
    Enable(bool),
    Menu(Option<SoundSlot>),
    Select(SoundSlot, Choice),
    Preview(SoundSlot),
    Choose(SoundSlot),
    Chosen(widget::Id, SoundSlot, Option<Result<Arc<[i16]>, String>>),
    Remove(SoundSlot),
    DownloadDiscords,
    DiscordDownloaded(bool),
    RemoveDiscords,
    SoundboardVolume(u32, bool),
    EntranceServer(usize),
    Entrance(Option<String>),
}

fn message(event: Event) -> Message {
    crate::app::settings(SettingsEvent::Sounds(event))
}

impl Settings {
    pub(in crate::settings) fn sound_event(
        &mut self,
        event: Event,
        cx: &mut Cx<'_>,
    ) -> Task<Message> {
        let files = &mut self.sound_editor;
        match event {
            Event::Enable(on) => {
                cx.layout.voice.custom_sound_set = Some(on);
                cx.keep("custom_sound_set", on);
                cx.layout.voice.apply_rings();
                *files = Editor::default();
            }
            Event::Menu(slot) => files.menu = slot,
            Event::SoundboardVolume(value, done) => {
                if !done {
                    files.soundboard = Some(value.min(100));
                    return Task::none();
                }
                // Where the drag or the keys left it; the core puts it on
                // the slider's curve.
                let value = files.soundboard.take().unwrap_or(value).min(100);
                cx.dispatch(Action::SoundboardVolume(value as f32));
            }
            Event::EntranceServer(index) => {
                files.entrance_server = index;
                self.open = None;
            }
            Event::Entrance(sound) => {
                let server = entrance_servers(cx.state())
                    .get(files.entrance_server)
                    .cloned()
                    .flatten();
                self.open = None;
                cx.dispatch(Action::SetJoinSound { server, sound });
            }
            Event::Select(slot, choice) => {
                files.menu = None;
                files.error = None;
                select(cx, slot, choice);
                preview(cx, files, slot);
            }
            Event::Preview(slot) => preview(cx, files, slot),
            Event::Choose(slot) => {
                if files.picking.is_some() {
                    return Task::none();
                }
                let pick = widget::Id::unique();
                let id = pick.clone();
                let (task, handle) = Task::perform(
                    async move {
                        let picked = rfd::AsyncFileDialog::new()
                            .set_title(tr("Choose a custom sound"))
                            .add_filter(tr("Audio"), &SOUND_EXTENSIONS)
                            .pick_file()
                            .await?;
                        Some(
                            tokio::task::spawn_blocking(move || {
                                custom_sounds::decode(slot, picked.path())
                            })
                            .await
                            .unwrap_or_else(|_| Err("Couldn't read the selected sound.".into())),
                        )
                    },
                    move |result| message(Event::Chosen(id.clone(), slot, result)),
                )
                .abortable();
                files.picking = Some((pick, handle.abort_on_drop()));
                files.menu = None;
                files.error = None;
                cx.touch();
                return task;
            }
            Event::Chosen(pick, slot, result) => {
                if files.picking.as_ref().is_none_or(|(id, _)| *id != pick) {
                    return Task::none();
                }
                files.picking = None;
                if let Some(result) = result {
                    let sounds = &mut cx.layout.voice.custom_sounds;
                    match result.and_then(|samples| {
                        sounds.upload(slot, &samples).map_err(|error| {
                            yapfast_core::i18n::fill(tr("Couldn't save the sound. {}"), &[&error])
                        })
                    }) {
                        Ok(()) => {
                            select(cx, slot, Choice::File);
                            preview(cx, files, slot);
                        }
                        Err(error) => files.error = Some((slot, error)),
                    }
                }
            }
            Event::Remove(_) if files.picking.is_some() => return Task::none(),
            Event::Remove(slot) => match cx.layout.voice.custom_sounds.remove(slot) {
                Ok(()) => {
                    let chosen = cx.layout.voice.custom_sound_choices.get(&slot);
                    if chosen.is_none_or(|choice| *choice == Choice::File) {
                        select(cx, slot, Choice::Default);
                    }
                    files.ring_preview = None;
                    files.error = None;
                }
                Err(error) => {
                    files.error = Some((
                        slot,
                        yapfast_core::i18n::fill(tr("Couldn't remove the sound. {}"), &[&error]),
                    ));
                }
            },
            Event::DownloadDiscords => {
                let sounds = &mut cx.layout.voice.custom_sounds;
                if std::mem::replace(&mut sounds.downloading, true) {
                    return Task::none();
                }
                sounds.failed = false;
                cx.touch();
                let root = cx.client.root().to_owned();
                return Task::perform(custom_sounds::download_discords(root), |result| {
                    if let Err(error) = &result {
                        tracing::warn!(
                            error = format!("{error:#}"),
                            "could not download Discord's sounds"
                        );
                    }
                    message(Event::DiscordDownloaded(result.is_ok()))
                });
            }
            Event::DiscordDownloaded(done) => discords_downloaded(cx, done),
            Event::RemoveDiscords => {
                files.ring_preview = None;
                let voice = &mut cx.layout.voice;
                if let Err(error) = voice.custom_sounds.remove_discords() {
                    tracing::warn!(%error, "could not delete Discord's sounds");
                }
                choose_discords(cx, false);
            }
        }
        cx.touch();
        Task::none()
    }
}

/// Discord's sounds came, and are the sound set; or they didn't, and nothing
/// changes.
pub fn discords_downloaded(cx: &mut Cx<'_>, done: bool) {
    let voice = &mut cx.layout.voice;
    if done {
        voice.custom_sounds.downloaded();
        choose_discords(cx, true);
    } else {
        voice.custom_sounds.downloading = false;
        voice.custom_sounds.failed = true;
    }
    cx.touch();
}

/// Makes Discord's sounds the sound set, or the instrument chosen before.
fn choose_discords(cx: &mut Cx<'_>, on: bool) {
    cx.layout.voice.discord_sounds = on;
    cx.keep("discord_sounds", on);
    cx.layout.voice.apply_rings();
}

fn select(cx: &mut Cx<'_>, slot: SoundSlot, choice: Choice) {
    let voice = &mut cx.layout.voice;
    // One that follows another keeps its default, or it would follow again.
    let follows = slot.app_sound().and_then(Sound::follows).is_some();
    if choice == Choice::Default && !voice.custom_sounds.has_own(slot) && !follows {
        voice.custom_sound_choices.remove(&slot);
    } else {
        voice.custom_sound_choices.insert(slot, choice);
    }
    cx.keep(
        "custom_sound_choices",
        &cx.layout.voice.custom_sound_choices,
    );
    if matches!(slot, SoundSlot::Ring | SoundSlot::Ringback) {
        cx.layout.voice.apply_rings();
    }
}

fn preview(cx: &Cx<'_>, files: &mut Editor, slot: SoundSlot) {
    files.ring_preview = None;
    let tone = match slot {
        SoundSlot::Ring => Tone::Incoming,
        SoundSlot::Ringback => Tone::Outgoing,
        _ => {
            if let Some(sound) = slot.app_sound() {
                try_sound(cx, sound);
            }
            return;
        }
    };
    match Ringer::preview(tone, cx.state().voice.speaker.as_deref()) {
        Ok(preview) => files.ring_preview = Some(preview),
        Err(error) => {
            files.error = Some((
                slot,
                yapfast_core::i18n::fill(tr("Couldn't play the sound. {}"), &[&error]),
            ));
        }
    }
}

impl<'a> Page<'a> {
    pub(in crate::settings) fn sounds_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let voice = &self.cx.layout.voice;
        let mut sets = SOUND_SETS.to_vec();
        let mut set = SoundSet::ALL
            .iter()
            .position(|set| *set == voice.sound_set)
            .unwrap_or(0);
        if voice.custom_sounds.any_discords() {
            if voice.plays_discords() {
                set = sets.len();
            }
            sets.push("Discord");
        }
        let volume = u32::from(voice.sound_volume.unwrap_or(100));
        let custom = voice.uses_custom_sounds();
        let sounds = self
            .card(Card::Sounds)
            .push(
                self.row(Key::SoundSet)
                    .end(self.end_dropdown(Drop::SoundSet, &sets, set, |index| {
                        pref(Pref::SoundSet(index))
                    }))
                    .view(look),
            )
            .push(self.discords_sounds())
            .push(
                self.row(Key::SoundVolume)
                    .end(
                        self.end_slider(
                            slider(tr("Event volume"), volume, 200, |value| {
                                pref(Pref::SoundVolume(value, false))
                            })
                            .on_release(pref(Pref::SoundVolume(volume, true))),
                        ),
                    )
                    .view(look),
            )
            .push(self.flip(
                Key::CurrentChannelSound,
                self.cx.layout.prefs.sound_in_current_channel,
                Pref::SoundInCurrentChannel,
            ))
            .push(self.flip(
                Key::AdjustEachSound,
                voice.adjust_each_sound,
                Pref::AdjustEach,
            ))
            .push(
                self.switch(
                    Key::CustomSounds,
                    custom,
                    Some(message(Event::Enable(!custom))),
                )
                .view(look),
            );
        let mut parts = vec![form::note(
            theme,
            tr(
                "Call tones and sounds for messages, voice and streams play on the speakers chosen for calls.",
            ),
        )];
        parts.extend(sounds.view(look));
        if custom || voice.adjust_each_sound {
            let mut each = form::section(tr("Each sound"));
            if custom {
                for (slot, name) in [
                    (SoundSlot::Ring, tr("Incoming call")),
                    (SoundSlot::Ringback, tr("Outgoing call")),
                ] {
                    each = each.push(form::padded(
                        self.sound_row(slot, text(name).size(15).color(theme.text).into()),
                    ));
                }
            }
            for (index, (&name, sound)) in SOUND_NAMES.iter().zip(Sound::ALL).enumerate() {
                let label: Element<'_, Message> = if voice.adjust_each_sound {
                    let value = u32::from(voice.each_volume(sound));
                    slider(name, value, 100, move |value| {
                        pref(Pref::EachSound(index, value, false))
                    })
                    .on_release(pref(Pref::EachSound(index, value, true)))
                    .view(theme)
                } else {
                    text(name).size(15).color(theme.text).into()
                };
                each = each.push(form::padded(
                    self.sound_row(SoundSlot::of_sound(sound), label),
                ));
            }
            parts.extend(each.view(look));
        }
        if self.linked() {
            parts.extend(self.soundboard_card());
        }
        form::sections(parts)
    }

    /// Discord's own sounds: Download, which also makes them the sound set,
    /// or Remove once they're here.
    fn discords_sounds(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let sounds = &self.cx.layout.voice.custom_sounds;
        let button = if sounds.downloading {
            action(theme, tr("Downloading..."), Kind::Plain, None)
        } else if sounds.has_discords() {
            let remove = message(Event::RemoveDiscords);
            action(theme, tr("Remove"), Kind::Plain, Some(remove))
        } else {
            let download = message(Event::DownloadDiscords);
            action(theme, tr("Download"), Kind::Plain, Some(download))
        };
        let row = self.row(Key::DiscordSounds).end(button);
        if sounds.failed {
            row.below(form::error(
                theme,
                tr("Couldn't download Discord's sounds. Check your connection and try again."),
            ))
        } else {
            row
        }
        .view(self.cx.look)
    }

    /// Discord's soundboard: how loud its sounds play, which Discord
    /// keeps (the slider follows a drag and what it's left at is sent),
    /// and the entrance sound.
    fn soundboard_card(self) -> Option<Element<'a, Message>> {
        let look = self.cx.look;
        let volume = crate::call::popups::device::soundboard_slider(
            self.cx,
            self.s.sound_editor.soundboard,
            |value, done| message(Event::SoundboardVolume(value, done)),
        );
        self.card(Card::Soundboard)
            .push(
                self.row(Key::SoundboardVolume)
                    .badge(self.discord_only())
                    .end(self.end_slider(volume))
                    .view(look),
            )
            .push(self.entrance_sound())
            .view(look)
    }

    /// The entrance sound: the server to choose one for, its sound,
    /// Choose (which needs Nitro) and Remove.
    fn entrance_sound(self) -> Element<'a, Message> {
        let settings = self.s;
        let theme = self.cx.look.theme;
        let state = self.cx.state;
        let servers = entrance_servers(state);
        let chosen = settings.sound_editor.entrance_server.min(servers.len() - 1);
        let server = servers[chosen].clone();
        let names: Vec<String> = std::iter::once(tr("All servers").to_owned())
            .chain(state.servers.iter().filter_map(|server| {
                yapfast_core::discord::parse_server(&server.id).map(|_| server.name.clone())
            }))
            .collect();
        let catalog = state.sound_catalog.as_ref();
        let sound = state
            .join_sounds
            .iter()
            .find(|join| join.server == server)
            .map(|join| {
                let named = catalog
                    .iter()
                    .flat_map(|groups| groups.iter())
                    .flat_map(|group| &group.sounds)
                    .find(|sound| sound.id == join.sound && sound.guild == join.guild);
                match (named, catalog) {
                    (Some(sound), _) => sound.name.clone(),
                    (None, None) => tr("Loading...").to_owned(),
                    (None, Some(_)) => tr("A sound that's gone").to_owned(),
                }
            });
        let nitro = self.cx.app.discord_nitro();
        let open = settings.open;
        let mut line = vec![
            container(
                form::dropdown(
                    names,
                    Some(chosen),
                    open == Some(Drop::Entrance),
                    crate::app::settings(SettingsEvent::Drop(Drop::Entrance)),
                    |index| message(Event::EntranceServer(index)),
                )
                .view(self.cx.look),
            )
            .width(200)
            .into(),
            form::readout(theme, sound.clone().unwrap_or_default(), tr("None"), false)
                .width(Length::Fill)
                .into(),
        ];
        // Choose opens the soundboard under it, a click on a sound
        // choosing it.
        let board = (nitro && open == Some(Drop::Start)).then(|| {
            let groups = catalog.map_or(&[][..], |groups| &groups[..]);
            let board = crate::call::popups::soundboard::sound_board(
                self.cx,
                tr("Choose an entrance sound"),
                groups,
                None,
                false,
                |sound| message(Event::Entrance(Some(sound.id.clone()))),
            );
            let panel = container(board).style(crate::controls::menu_panel(theme));
            crate::controls::themed_outline(panel, theme, "menu", theme.menu_line, 1.0, 8.0)
        });
        let choose: Element<'a, Message> = crate::popover::Popover::new(
            action(
                theme,
                tr("Choose"),
                Kind::Plain,
                nitro.then(|| crate::app::settings(SettingsEvent::Drop(Drop::Start))),
            ),
            board,
            crate::popover::Side::Below,
        )
        .width(crate::popover::Width::Own(
            crate::call::popups::SOUNDBOARD_WIDTH,
        ))
        .right()
        .gap(6.0)
        .outside(crate::app::settings(SettingsEvent::Drop(Drop::Start)))
        .into();
        line.push(choose);
        if sound.is_some() {
            line.push(
                action(
                    theme,
                    tr("Remove"),
                    Kind::Ghost,
                    Some(message(Event::Entrance(None))),
                )
                .into(),
            );
        }
        self.row(Key::EntranceSound)
            .badge(self.discord_only())
            .off((!nitro).then_some(tr(
                "Entrance sounds play to everyone as you join a voice channel. They need Nitro.",
            )))
            .below(row(line).spacing(8).align_y(Alignment::Center))
            .view(self.cx.look)
    }

    fn sound_row(&self, slot: SoundSlot, label: Element<'a, Message>) -> Element<'a, Message> {
        let look = self.cx.look;
        let voice = &self.cx.layout.voice;
        let files = &self.s.sound_editor;
        let play = look
            .icon_button(Icon::Play, tr("Play"), message(Event::Preview(slot)))
            .size(32.0, 18);
        if !voice.uses_custom_sounds() {
            return form::beside(label, play);
        }

        let has_file = voice.custom_sounds.has_own(slot);
        let can_change = files.picking.is_none();
        let open = files.menu == Some(slot);
        let mut options = vec![(tr("Default"), Some(Choice::Default)), (tr("Custom"), None)];
        if has_file {
            options.push((tr("Uploaded file"), Some(Choice::File)));
        }
        let selected = Some(voice.sound_choice(slot));
        let current = options.iter().position(|(_, choice)| *choice == selected);
        let source = form::dropdown(
            options.iter().map(|(name, _)| (*name).to_owned()).collect(),
            current,
            open,
            message(Event::Menu((!open).then_some(slot))),
            move |index| {
                message(match options[index].1 {
                    Some(choice) => Event::Select(slot, choice),
                    None => Event::Choose(slot),
                })
            },
        )
        .width(136.0)
        .enabled(can_change)
        .view(look);
        let mut actions = row![].spacing(4).align_y(Alignment::Center);
        if has_file {
            actions = actions.push(
                look.icon_button(
                    Icon::X,
                    tr("Remove uploaded file"),
                    can_change.then(|| message(Event::Remove(slot))),
                )
                .size(32.0, 18),
            );
        }
        let actions = actions.push(source).push(play);
        let page_width = look.window.width - NAV - 2.0 * (MARGIN + form::PAGE_SIDE);
        let row = if page_width < 370.0 {
            column![label, actions.wrap().vertical_spacing(4)]
                .spacing(6)
                .into()
        } else {
            form::beside(label, actions)
        };
        if let Some((failed, error)) = &files.error
            && *failed == slot
        {
            return column![row, form::error(look.theme, error.as_str())]
                .spacing(4)
                .into();
        }
        row
    }
}

/// The servers an entrance sound can be chosen for: every server (none),
/// then each Discord server by its own id.
fn entrance_servers(state: &AppState) -> Vec<Option<String>> {
    std::iter::once(None)
        .chain(state.servers.iter().filter_map(|server| {
            yapfast_core::discord::parse_server(&server.id).map(|guild| Some(guild.to_owned()))
        }))
        .collect()
}

/// The entrance sounds' pictures, while Choose's soundboard is open.
pub fn entrance_pictures(app: &App) -> Vec<String> {
    let open = app.win.settings.get().is_some_and(|settings| {
        settings.open == Some(Drop::Start) && settings.section() == crate::settings::Section::Sounds
    });
    if !open {
        return Vec::new();
    }
    app.client
        .state()
        .sound_catalog
        .iter()
        .flat_map(|groups| groups.iter())
        .flat_map(|group| &group.sounds)
        .filter_map(|sound| sound.picture.clone())
        .collect()
}
