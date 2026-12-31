//! Voice & video, in five cards: the microphone and speakers with their
//! volumes and the mic test; how the microphone is sent (voice activity
//! with the gate's sensitivity, or push to talk with its key and release
//! delay); what Yapfast does to the voice (noise suppression, evening out,
//! the room's echo); the camera with its preview and how streams are
//! encoded; and, folded, how Discord calls send the microphone.
//!
//! While it shows it may run three things, each gone when it's left: the
//! camera being tried, the Discord gate's meter (for the mic test's
//! notches and the gate's slider, and played back while the test runs)
//! and the push-to-talk key's recording.

use iced::{
    Alignment, Color, Element, Length,
    widget::{column, container, text},
};
use yapfast_core::i18n::later;
use yapfast_core::{
    application::Action,
    i18n::{self, tr},
    keybinds::Shortcut,
    noise::{Strength, Suppressor},
    picture::Feed,
    voice::{Command, Device},
    voice_modules::{DEFAULT_KBPS, LEAST_KBPS, MOST_BOOST_DB, MOST_KBPS},
    voice_settings::Change,
    volume::MAX_PERCENT,
};

use super::{Card, Drop, Event as SettingsEvent, Key, Page, Settings, pages::Pref};
use crate::{
    app::Message,
    call::{device_rows, volume_slider},
    controls::{Kind, action, slider},
    ctx::{Cx, Pref as Shown, Request},
    fonts::SEMIBOLD,
    form,
    layout::InputMode,
    pictures::Icon,
    video::Video,
};

/// The camera's preview: its key among the window's video sources, and the
/// size it's filmed at.
pub const CAMERA_TEST: &str = "camera:settings";
const PREVIEW: (u32, u32) = (400, 225);
/// How often the gate's meter is drawn anew while it shows.
const METER_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

const SUPPRESSORS: &[Suppressor] = Suppressor::choices();
const STRENGTHS: [Strength; 3] = [Strength::Full, Strength::Medium, Strength::Light];

/// The settings apps change too that the person changes with `event`, for the
/// core to know.
fn chosen(event: &Event, voice: &crate::layout::Voice) -> Option<Change> {
    let mut chosen = Change::default();
    match *event {
        Event::Volume(true, value, _) => chosen.microphone_volume = Some(value as u16),
        Event::Volume(false, value, _) => chosen.speaker_volume = Some(value as u16),
        Event::UnmuteOnJoin(on) => chosen.mute_next = Some(!on),
        Event::LevelVoice(true) if voice.gain_control == Some(false) => {
            chosen.gain_control = Some(true);
        }
        Event::DiscordVoiceQos(on) => chosen.priority = Some(on),
        Event::Noise(index) => chosen = crate::call::noise_chosen(SUPPRESSORS[index.min(2)]),
        Event::InputMode(push) => chosen.push_to_talk = Some(push),
        Event::Sensitivity(value, _) => chosen.sensitivity = Some(value as i32 - 80),
        Event::TalkDelay(value, _) => chosen.release_delay = Some(value),
        _ => return None,
    }
    Some(chosen)
}

/// What Voice runs while it shows.
#[derive(Default)]
pub struct Voice {
    /// The camera being tried, and why it couldn't start.
    pub camera: Option<(yapfast_core::camera::Camera, Feed)>,
    pub camera_note: String,
    /// The Discord gate's meter while Voice shows, read as it's drawn;
    /// it plays the microphone back while the mic test runs.
    pub gate: Option<yapfast_core::discord_audio::GateMeter>,
    /// The mic test: the microphone, as a call's processing leaves it,
    /// played back through the speakers.
    pub testing: bool,
    /// The test deafened the call, to undeafen as the test ends.
    pub test_deafened: bool,
    /// The call as the test last saw it: going on, and deafened.
    pub test_saw: (bool, bool),
    /// How many times the camera being tried started or stopped.
    pub tries: u32,
}

#[derive(Clone, Debug)]
pub enum Event {
    Device(Drop, usize),
    Refresh,
    TestCamera,
    MicTest,
    Volume(bool, u32, bool),
    UnmuteOnJoin(bool),
    DockPeople(bool),
    LevelVoice(bool),
    Dereverb(bool),
    WindowsEffects(bool),
    DiscordVoiceQos(bool),
    UndoAppVoice(bool),
    Noise(usize),
    Strength(usize),
    InputMode(bool),
    Sensitivity(u32, bool),
    TalkDelay(u32, bool),
    /// The voice modules: see [`yapfast_core::voice_modules`].
    RawMicrophone(bool),
    StereoMicrophone(bool),
    Bitrate(u32, bool),
    ConstantBitrate(bool),
    Boost(u32, bool),
}

impl Settings {
    /// Voice shows: the devices are listed again, and the gate's meter
    /// starts if its slider shows.
    pub(super) fn enter_voice(&mut self, cx: &mut Cx<'_>) {
        cx.dispatch(Action::Voice(Command::Devices));
        self.meter_gate(cx);
    }

    /// The gate's meter runs while Voice shows, wherever Discord voice
    /// has sound: the mic test's notches light to it whether the test
    /// plays or not, and the gate's slider draws over it. Elsewhere only
    /// for the slider, which then says the level isn't available.
    pub(super) fn meter_gate(&mut self, cx: &Cx<'_>) {
        let slider = super::discord_linked(cx.state())
            && cx.layout.voice.input_mode == InputMode::VoiceActivity
            && cx.layout.voice.voice_modules.processed();
        let wanted = (yapfast_core::discord_audio::AVAILABLE || slider || self.voice.testing)
            && self.section() == super::Section::Voice;
        match (wanted, self.voice.gate.is_some()) {
            (true, false) => {
                let voice = &cx.state().voice;
                self.voice.gate = Some(yapfast_core::discord_audio::GateMeter::start(
                    voice.microphone.as_deref(),
                    voice.speaker.as_deref(),
                    self.voice.testing,
                ));
            }
            (false, true) => self.voice.gate = None,
            _ => {}
        }
    }

    /// Starts the mic test, as Discord's does: a connected call is
    /// deafened (and so muted) while it runs, unless it already is. A
    /// call still joining isn't; it ends the test once it connects
    /// undeafened.
    fn start_mic_test(&mut self, cx: &mut Cx<'_>) {
        let voice = &cx.state().voice;
        let ready = crate::call::voice_ready(voice);
        self.voice.test_saw = (ready, voice.deafened);
        if ready && !voice.deafened {
            self.voice.test_deafened = true;
            cx.dispatch(Action::Voice(Command::Deafen(true)));
        }
        self.voice.testing = true;
        // Started again, to play back.
        self.voice.gate = None;
        self.meter_gate(cx);
    }

    /// Ends the mic test, if it runs: the call it deafened hears again,
    /// muted as it was, as undeafening leaves it. The meter goes;
    /// [`Self::meter_gate`] starts it again, without playback, while
    /// Voice still shows.
    pub(super) fn end_mic_test(&mut self, cx: &mut Cx<'_>) {
        if !std::mem::take(&mut self.voice.testing) {
            return;
        }
        self.voice.gate = None;
        // Whether or not the backend has said the call is deafened yet.
        if std::mem::take(&mut self.voice.test_deafened) && cx.state().voice.active() {
            cx.dispatch(Action::Voice(Command::Deafen(false)));
        }
    }

    /// The call changed: undeafened, or joined undeafened, while the mic
    /// test runs, it ends, as Discord's does, rather than play the
    /// microphone back into a call that hears. Only a change ends it: the
    /// deafening the test asked for comes back from the backend later.
    pub fn voice_sync(&mut self, cx: &mut Cx<'_>) {
        if !self.voice.testing {
            return;
        }
        let voice = &cx.state().voice;
        let now = (crate::call::voice_ready(voice), voice.deafened);
        let before = std::mem::replace(&mut self.voice.test_saw, now);
        let hears = now == (true, false);
        if hears && (before == (true, true) || !before.0) {
            // Undeafened by hand: nothing to put back.
            self.voice.test_deafened = false;
            self.end_mic_test(cx);
            self.meter_gate(cx);
            cx.touch();
        }
    }

    /// The camera being tried, for the window's video sources, and how
    /// many times it started or stopped, so the root places the videos
    /// again as it does.
    pub fn camera_test(&self) -> (Option<&Feed>, u32) {
        let feed = self.voice.camera.as_ref().map(|(_, feed)| feed);
        (feed, self.voice.tries)
    }

    pub(super) fn voice_event(&mut self, event: Event, cx: &mut Cx<'_>) {
        if let Some(chosen) = chosen(&event, &cx.layout.voice) {
            cx.dispatch(Action::VoiceChosen(Box::new(chosen)));
        }
        let root = cx.client.root().to_owned();
        let voice = &mut cx.layout.voice;
        match event {
            Event::Device(drop, index) => {
                self.open = None;
                let state = &cx.state().voice;
                let devices = match drop {
                    Drop::Microphone => &state.microphones,
                    Drop::Speaker => &state.speakers,
                    _ => &state.cameras,
                };
                let Some(id) = devices.get(index).map(|device| device.id.clone()) else {
                    return;
                };
                let command = match drop {
                    Drop::Microphone => Command::Microphone(Some(id)),
                    Drop::Speaker => Command::Speaker(Some(id)),
                    _ => Command::Camera(id),
                };
                cx.dispatch(Action::Voice(command));
                // The meter follows the microphone chosen, and the mic
                // test the speakers too; the camera being tried the
                // camera.
                let restart = match drop {
                    Drop::Microphone => self.voice.gate.is_some(),
                    Drop::Speaker => self.voice.testing,
                    _ => false,
                };
                if restart {
                    self.voice.gate = None;
                    self.meter_gate(cx);
                }
                if drop == Drop::Camera && self.voice.camera.is_some() {
                    self.voice.camera = None;
                    self.test_camera(cx);
                }
            }
            Event::Refresh => cx.dispatch(Action::Voice(Command::Devices)),
            Event::MicTest => {
                if self.voice.testing {
                    self.end_mic_test(cx);
                    self.meter_gate(cx);
                } else {
                    self.start_mic_test(cx);
                }
            }
            Event::TestCamera => {
                let testing = self.voice.camera.is_some();
                self.voice.camera = None;
                self.voice.camera_note.clear();
                self.voice.tries += 1;
                if !testing {
                    self.test_camera(cx);
                }
                return;
            }
            Event::Volume(input, value, done) => {
                let value = value.min(u32::from(MAX_PERCENT)) as u16;
                let (kept, key) = if input {
                    (&mut voice.microphone_volume, "microphone_volume")
                } else {
                    (&mut voice.speaker_volume, "speaker_volume")
                };
                *kept = Some(value);
                voice.play_volumes();
                if done {
                    crate::layout::store(&root, key, value);
                }
                return;
            }
            Event::UnmuteOnJoin(on) => {
                cx.layout.unmute_on_join = Some(on);
                crate::layout::store(&root, "unmute_on_join", on);
            }
            Event::DockPeople(on) => {
                cx.layout.dock_people = on;
                crate::layout::store(&root, "dock_people", on);
            }
            Event::LevelVoice(on) => {
                voice.level_voice = Some(on);
                yapfast_core::leveling::set_enabled(on);
                crate::layout::store(&root, "level_voice", on);
                if on && voice.gain_control == Some(false) {
                    voice.gain_control = None;
                    yapfast_core::leveling::set_gain_control(true);
                    crate::layout::store(&root, "gain_control", true);
                }
            }
            Event::UndoAppVoice(on) => {
                voice.undo_app_voice = Some(on);
                yapfast_core::voice_settings::set_undoes_apps(on);
                crate::layout::store(&root, "undo_app_voice", on);
            }
            Event::Dereverb(on) => {
                voice.reduce_room_echo = on;
                yapfast_core::noise::set_dereverb(on);
                crate::layout::store(&root, "reduce_room_echo", on);
            }
            Event::DiscordVoiceQos(on) => {
                voice.discord_voice_qos = on;
                yapfast_core::discord_network::set_voice_priority(on);
                crate::layout::store(&root, "discord_voice_qos", on);
            }
            Event::WindowsEffects(on) => {
                voice.windows_microphone_effects = on;
                yapfast_core::set_windows_effects(on);
                crate::layout::store(&root, "windows_microphone_effects", on);
            }
            Event::Noise(index) => {
                self.open = None;
                let suppressor = SUPPRESSORS[index.min(SUPPRESSORS.len() - 1)];
                voice.noise_suppression = suppressor;
                yapfast_core::noise::set(suppressor);
                crate::layout::store(&root, "noise_suppression", suppressor);
                cx.request(Request::Changed(Shown::Noise));
            }
            Event::Strength(index) => {
                self.open = None;
                voice.noise_strength = STRENGTHS[index.min(2)];
                yapfast_core::noise::set_strength(voice.noise_strength);
                crate::layout::store(&root, "noise_strength", voice.noise_strength);
            }
            Event::InputMode(push) => {
                voice.input_mode = if push {
                    InputMode::PushToTalk
                } else {
                    InputMode::VoiceActivity
                };
                yapfast_core::push_to_talk::set_on(voice.input_mode == InputMode::PushToTalk);
                crate::layout::store(&root, "input_mode", voice.input_mode);
                cx.request(Request::Changed(Shown::Keybinds));
            }
            Event::Sensitivity(value, done) => {
                let decibels = value as i32 - 80;
                voice.input_sensitivity = Some(decibels);
                yapfast_core::noise::set_sensitivity(decibels as f32);
                if done {
                    crate::layout::store(&root, "input_sensitivity", decibels);
                }
                return;
            }
            Event::TalkDelay(value, done) => {
                let delay = value.min(yapfast_core::push_to_talk::MOST_RELEASE_DELAY);
                voice.push_to_talk_release_delay = Some(delay);
                yapfast_core::push_to_talk::set_release_delay(delay);
                if done {
                    crate::layout::store(&root, "push_to_talk_release_delay", delay);
                }
                return;
            }
            Event::RawMicrophone(on) | Event::StereoMicrophone(on) => {
                let modules = &mut voice.voice_modules;
                if matches!(event, Event::RawMicrophone(_)) {
                    modules.raw = on;
                } else {
                    modules.stereo = on;
                }
                yapfast_core::voice_modules::set(*modules);
                crate::layout::store(&root, "voice_modules", *modules);
                // Equalizer APO and the like run as Windows' effects, which
                // raw mode in WASAPI skips: a raw microphone lets them run,
                // until turned off again.
                if cfg!(windows)
                    && on
                    && matches!(event, Event::RawMicrophone(_))
                    && !voice.windows_microphone_effects
                {
                    voice.windows_microphone_effects = true;
                    yapfast_core::set_windows_effects(true);
                    crate::layout::store(&root, "windows_microphone_effects", true);
                }
                // The meter hears the microphone as calls will, and its
                // slider shows only while the gate runs.
                self.voice.gate = None;
                self.meter_gate(cx);
            }
            Event::Bitrate(value, done) => {
                let modules = &mut voice.voice_modules;
                modules.bitrate_kbps = (value + LEAST_KBPS).min(MOST_KBPS);
                yapfast_core::voice_modules::set(*modules);
                if done {
                    crate::layout::store(&root, "voice_modules", *modules);
                }
                return;
            }
            Event::ConstantBitrate(on) => {
                let modules = &mut voice.voice_modules;
                modules.constant_bitrate = on;
                yapfast_core::voice_modules::set(*modules);
                crate::layout::store(&root, "voice_modules", *modules);
            }
            Event::Boost(value, done) => {
                let modules = &mut voice.voice_modules;
                modules.boost_db = value.min(MOST_BOOST_DB as u32) as f32;
                yapfast_core::voice_modules::set(*modules);
                if done {
                    crate::layout::store(&root, "voice_modules", *modules);
                }
                return;
            }
        }
        cx.touch();
    }

    /// Starts trying the camera chosen, or says why it can't.
    fn test_camera(&mut self, cx: &Cx<'_>) {
        let camera = cx.state().voice.camera.as_deref();
        // In the window's pixels.
        let scale = cx.scale;
        let feed = Feed::new();
        feed.show_at(Some((
            (PREVIEW.0 as f32 * scale).round() as u32,
            (PREVIEW.1 as f32 * scale).round() as u32,
        )));
        self.voice.tries += 1;
        match yapfast_core::camera::Camera::open(camera, Box::new(feed.sink())) {
            Ok(camera) => self.voice.camera = Some((camera, feed)),
            Err(error) => {
                self.voice.camera_note = yapfast_core::voice::said(
                    &error.to_string(),
                    tr("Could not start your camera."),
                    tr("No camera found. Connect one and try again."),
                );
            }
        }
    }
}

/// A device's dropdown at a row's end, wide enough for a device's name.
const DEVICE: f32 = 280.0;
/// Why a setting of the voice processing rests while the microphone goes
/// out raw or in stereo.
const UNPROCESSED: &str =
    later("Off while your microphone goes out raw or in stereo. See Advanced, below.");

impl<'a> Page<'a> {
    /// Voice & Video: the devices, how the microphone is sent, what
    /// Yapfast does to the voice, the camera and streams, and folded
    /// under Advanced what few people change.
    pub(super) fn voice_page(self) -> Element<'a, Message> {
        form::sections(
            self.devices_card()
                .into_iter()
                .chain(self.input_card())
                .chain(self.processing_card())
                .chain(self.video_card())
                .chain(self.advanced_voice_card()),
        )
    }

    /// A device's dropdown, greyed without one to choose.
    fn device(
        self,
        drop: Drop,
        devices: &'a [Device],
        chosen: Option<&str>,
    ) -> Element<'a, Message> {
        let (options, current) = device_rows(devices, chosen);
        form::dropdown(
            options,
            current,
            self.s.open == Some(drop),
            crate::app::settings(SettingsEvent::Drop(drop)),
            move |index| voice_message(Event::Device(drop, index)),
        )
        .width(DEVICE)
        .view(self.cx.look)
    }

    /// The microphone and the speakers with their volumes, and the mic
    /// test.
    fn devices_card(self) -> Option<Element<'a, Message>> {
        let look = self.cx.look;
        let theme = look.theme;
        let state = &self.cx.state.voice;
        let voice = &self.cx.layout.voice;
        let mic_volume = u32::from(voice.microphone_volume.unwrap_or(100));
        let speaker_volume = u32::from(voice.speaker_volume.unwrap_or(100));
        let volume = |input: bool, value: u32| {
            self.end_slider(
                volume_slider(
                    if input {
                        tr("Microphone volume")
                    } else {
                        tr("Speaker volume")
                    },
                    value,
                    move |value| voice_message(Event::Volume(input, value, false)),
                )
                .on_release(voice_message(Event::Volume(input, value, true))),
            )
        };
        let refresh = action(
            theme,
            tr("Refresh devices"),
            Kind::Ghost,
            Some(voice_message(Event::Refresh)),
        )
        .small()
        .icon(look.icon(Icon::Refresh, 16, crate::theme::rgb(theme.secondary)));
        let mut card = self
            .card_with(Card::Devices, refresh)
            .push(
                self.row(Key::Microphone)
                    .off(
                        state
                            .microphones
                            .is_empty()
                            .then_some(tr("No microphone found. Connect one, then refresh.")),
                    )
                    .end(self.device(
                        Drop::Microphone,
                        &state.microphones,
                        state.microphone.as_deref(),
                    ))
                    .view(look),
            )
            .push(
                self.row(Key::MicrophoneVolume)
                    .end(volume(true, mic_volume))
                    .view(look),
            )
            .push(
                self.row(Key::Speakers)
                    .off(
                        state
                            .speakers
                            .is_empty()
                            .then_some(tr("No speakers found. Connect some, then refresh.")),
                    )
                    .end(self.device(Drop::Speaker, &state.speakers, state.speaker.as_deref()))
                    .view(look),
            )
            .push(
                self.row(Key::SpeakerVolume)
                    .end(volume(false, speaker_volume))
                    .view(look),
            );
        if yapfast_core::discord_audio::AVAILABLE {
            card = card.push(self.mic_test());
        }
        card.view(look)
    }

    /// How the microphone is sent: voice activity with the gate's
    /// sensitivity, or push to talk with its key and release delay; and
    /// whether a call is joined unmuted.
    fn input_card(self) -> Option<Element<'a, Message>> {
        let look = self.cx.look;
        let theme = look.theme;
        let voice = &self.cx.layout.voice;
        let push = voice.input_mode == InputMode::PushToTalk;
        let mut card = self.card(Card::Input).push(
            self.row(Key::InputMode)
                .hint(if push {
                    tr("Yapfast sends your microphone only while you hold a key.")
                } else {
                    tr("Yapfast sends your voice when it hears you speak.")
                })
                .end(
                    container(crate::controls::choices_within(
                        theme,
                        &[tr("Voice activity"), tr("Push to talk")],
                        usize::from(push),
                        form::ROW_END,
                        |index| voice_message(Event::InputMode(index == 1)),
                    ))
                    .width(form::ROW_END),
                )
                .view(look),
        );
        if push {
            card = card.extend(self.push_to_talk());
        } else if self.linked() {
            card = card.push(self.sensitivity());
        }
        let unmute = self.cx.layout.unmute_on_join.unwrap_or(true);
        card.push(
            self.switch(
                Key::UnmuteOnJoin,
                unmute,
                Some(voice_message(Event::UnmuteOnJoin(!unmute))),
            )
            .view(look),
        )
        .view(look)
    }

    /// What Yapfast does to the voice before it's sent: noise suppression
    /// and its strength, evening it out, and the room's echo. All but
    /// evening out are Discord calls' own, and rest while the microphone
    /// goes out raw.
    fn processing_card(self) -> Option<Element<'a, Message>> {
        let look = self.cx.look;
        let voice = &self.cx.layout.voice;
        let linked = self.linked();
        let processed = voice.voice_modules.processed();
        let rests = (!processed).then_some(tr(UNPROCESSED));
        let mut card = self.card(Card::Processing);
        if linked {
            let noise = SUPPRESSORS
                .iter()
                .position(|kind| *kind == voice.noise_suppression.effective())
                .unwrap_or(0);
            let strength = STRENGTHS
                .iter()
                .position(|kind| *kind == voice.noise_strength)
                .unwrap_or(1);
            let suppresses = voice.noise_suppression != Suppressor::Off;
            card = card
                .push(
                    self.row(Key::NoiseSuppression)
                        .badge(self.discord_only())
                        .off(rests)
                        .end(self.end_choice(
                            Drop::NoiseSuppression,
                            &["DeepFilterNet", "RNNoise", tr("Off")][3 - SUPPRESSORS.len()..],
                            noise,
                            super::END,
                            processed,
                            |index| voice_message(Event::Noise(index)),
                        ))
                        .view(look),
                )
                .push(
                    self.row(Key::NoiseStrength)
                        .badge(self.discord_only())
                        .off(rests.or((!suppresses).then_some(tr("Noise suppression is off."))))
                        .end(self.end_choice(
                            Drop::NoiseStrength,
                            &[tr("Full"), tr("Medium"), tr("Light")],
                            strength,
                            super::END,
                            processed && suppresses,
                            |index| voice_message(Event::Strength(index)),
                        ))
                        .view(look),
                );
        }
        // Evening out is every call's; raw microphone is Discord's, so
        // with Matrix in the build the switch still counts there.
        let level = voice.level_voice.unwrap_or(true) && voice.gain_control.unwrap_or(true);
        let level_rests = rests.filter(|_| linked && !cfg!(feature = "matrix"));
        card = card.push(
            self.switch(
                Key::LevelVoice,
                level,
                level_rests
                    .is_none()
                    .then(|| voice_message(Event::LevelVoice(!level))),
            )
            .off(level_rests)
            .view(look),
        );
        if linked {
            let dereverb = voice.reduce_room_echo;
            card = card.push(
                self.switch(
                    Key::RoomEcho,
                    dereverb,
                    processed.then(|| voice_message(Event::Dereverb(!dereverb))),
                )
                .badge(self.discord_only())
                .off(rests)
                .view(look),
            );
        }
        card.view(look)
    }

    /// The camera with its preview, shown only while it's tried, and how
    /// streams are captured, encoded and previewed.
    fn video_card(self) -> Option<Element<'a, Message>> {
        let settings = self.s;
        let look = self.cx.look;
        let theme = look.theme;
        let state = &self.cx.state.voice;
        let voice = &self.cx.layout.voice;
        let testing = settings.voice.camera.is_some();
        let mut preview = self.row(Key::CameraTest).end(
            action(
                theme,
                if testing {
                    tr("Stop video")
                } else {
                    tr("Test video")
                },
                Kind::Plain,
                (!state.cameras.is_empty()).then(|| voice_message(Event::TestCamera)),
            )
            .small(),
        );
        if testing || !settings.voice.camera_note.is_empty() {
            preview = preview.below(container(self.camera_preview()).max_width(PREVIEW.0 as f32));
        }
        let encode = voice.gpu_encoding.unwrap_or(true);
        // Only Linux decodes streams on the GPU by choice.
        let decode = cfg!(target_os = "linux").then(|| {
            let decode = voice.gpu_decoding.unwrap_or(true);
            self.switch(
                Key::GpuDecoding,
                decode,
                Some(pref_message(Pref::GpuDecoding(!decode))),
            )
            .view(look)
        });
        let card = self
            .card(Card::Video)
            .push(
                self.row(Key::Camera)
                    .off(
                        state
                            .cameras
                            .is_empty()
                            .then_some(tr("No camera found. Connect one, then refresh.")),
                    )
                    .end(self.device(Drop::Camera, &state.cameras, state.camera.as_deref()))
                    .view(look),
            )
            .push(preview.view(look))
            .push(
                self.switch(
                    Key::GpuEncoding,
                    encode,
                    Some(pref_message(Pref::GpuEncoding(!encode))),
                )
                .view(look),
            );
        let card = match decode {
            Some(decode) => card.push(decode),
            None => card,
        };
        card.push(
            self.switch(
                Key::LivePreview,
                voice.enhanced_live_preview,
                Some(pref_message(Pref::EnhancedLivePreview(
                    !voice.enhanced_live_preview,
                ))),
            )
            .view(look),
        )
        .push(self.flip(
            Key::HideShareCursor,
            voice.hide_share_cursor,
            Pref::HideShareCursor,
        ))
        .view(look)
    }

    /// The camera's preview, 16:9 at the column's width: black in every
    /// theme, as a camera's picture.
    fn camera_preview(self) -> Element<'a, Message> {
        let settings = self.s;
        iced::widget::responsive(move |size| {
            let testing = settings.voice.camera.is_some();
            let frame = (testing && self.cx.video.has(CAMERA_TEST)).then(|| {
                Element::from(
                    Video::new(self.cx.video, CAMERA_TEST, Color::BLACK).scale(self.cx.scale),
                )
            });
            let grey = crate::tile::NOTE;
            let body = frame.unwrap_or_else(|| {
                let note = if !settings.voice.camera_note.is_empty() {
                    settings.voice.camera_note.as_str()
                } else {
                    tr("Starting your camera...")
                };
                column![
                    self.cx.look.glyph(Icon::Video, 30, grey),
                    text(note).size(14).color(grey).center()
                ]
                .spacing(10)
                .padding(12)
                .align_x(Alignment::Center)
                .into()
            });
            container(body)
                .center_x(size.width)
                .height(size.width * 9.0 / 16.0)
                .align_y(Alignment::Center)
                .clip(true)
                .style(|_| crate::style::rounded(Color::BLACK, 8))
                .into()
        })
        .height(Length::Shrink)
        .into()
    }

    /// How Discord calls send the microphone, past Discord's own
    /// settings: raw, stereo, the bitrate and the boost; the packets'
    /// priority and, on Windows, Windows' own effects. Folded until
    /// opened.
    fn advanced_voice_card(self) -> Option<Element<'a, Message>> {
        if !self.linked() {
            return None;
        }
        let look = self.cx.look;
        let card = self.card(Card::VoiceAdvanced);
        if !self.unfolded(Card::VoiceAdvanced) {
            // Its title alone, which opens it.
            return card.view(look);
        }
        let voice = &self.cx.layout.voice;
        let modules = voice.voice_modules;
        let badge = self.discord_only();
        let kbps = modules.bitrate_kbps.clamp(LEAST_KBPS, MOST_KBPS);
        let boost = modules.boost_db.clamp(0.0, MOST_BOOST_DB).round() as u32;
        let gain = 10f32.powf(boost as f32 / 20.0);
        let mut bitrate = self.row(Key::Bitrate).badge(badge).end(
            self.end_slider(
                slider(
                    tr("Bitrate"),
                    kbps - LEAST_KBPS,
                    MOST_KBPS - LEAST_KBPS,
                    |value| voice_message(Event::Bitrate(value, false)),
                )
                .step(1)
                .mark(false)
                .shown(format!("{kbps} kbps"))
                .on_release(voice_message(Event::Bitrate(kbps - LEAST_KBPS, true))),
            ),
        );
        if kbps > DEFAULT_KBPS {
            bitrate = bitrate.hint(i18n::fill(tr("Uses about {} KB of upload a second, and a weak connection may drop more of it."), &[&(kbps / 8)]));
        }
        let mut loud = self.row(Key::MicrophoneBoost).badge(badge).end(
            self.end_slider(
                slider(
                    tr("Microphone boost"),
                    boost,
                    MOST_BOOST_DB as u32,
                    |value| voice_message(Event::Boost(value, false)),
                )
                .step(1)
                .mark(false)
                .shown(if boost == 0 {
                    tr("Off").to_owned()
                } else {
                    format!("+{boost} dB (x{gain:.1})")
                })
                .on_release(voice_message(Event::Boost(boost, true))),
            ),
        );
        if boost > 0 {
            loud = loud.hint(tr(
                "Past what your microphone can reach, so loud sounds clip.",
            ));
        }
        let mut card = card
            .push(
                self.switch(
                    Key::RawMicrophone,
                    modules.raw,
                    Some(voice_message(Event::RawMicrophone(!modules.raw))),
                )
                .badge(badge)
                .view(look),
            )
            .push(
                self.switch(
                    Key::StereoMicrophone,
                    modules.stereo,
                    Some(voice_message(Event::StereoMicrophone(!modules.stereo))),
                )
                .badge(badge)
                .view(look),
            )
            .push(bitrate.view(look))
            .push(
                self.switch(
                    Key::ConstantBitrate,
                    modules.constant_bitrate,
                    Some(voice_message(Event::ConstantBitrate(
                        !modules.constant_bitrate,
                    ))),
                )
                .badge(badge)
                .view(look),
            )
            .push(loud.view(look));
        if cfg!(any(windows, target_os = "linux")) {
            let qos = voice.discord_voice_qos;
            card = card.push(
                self.switch(
                    Key::PacketPriority,
                    qos,
                    Some(voice_message(Event::DiscordVoiceQos(!qos))),
                )
                .badge(badge)
                .view(look),
            );
        }
        let undo = voice.undo_app_voice.unwrap_or(true);
        card = card.push(
            self.switch(
                Key::UndoAppVoice,
                undo,
                Some(voice_message(Event::UndoAppVoice(!undo))),
            )
            .badge(badge)
            .view(look),
        );
        if cfg!(windows) {
            let effects = voice.windows_microphone_effects;
            card = card.push(
                self.switch(
                    Key::WindowsEffects,
                    effects,
                    Some(voice_message(Event::WindowsEffects(!effects))),
                )
                .badge(badge)
                .view(look),
            );
        }
        card.view(look)
    }

    /// Push to talk's key, with its recording, and its release delay.
    fn push_to_talk(self) -> [Element<'a, Message>; 2] {
        let settings = self.s;
        let look = self.cx.look;
        let theme = look.theme;
        let voice = &self.cx.layout.voice;
        let recorded = settings.recorded(super::keybinds::Target::Talk);
        let recording = recorded.is_some();
        let key = voice
            .push_to_talk_key
            .as_ref()
            .map(Shortcut::name)
            .unwrap_or_default();
        let note = if recording {
            tr("Press the keys to hold while you talk, together. Escape stops without changing it.")
                .to_owned()
        } else if key.is_empty() {
            tr("Push to talk is on, but no keybind is set, so your microphone sends nothing.")
                .to_owned()
        } else {
            self.cx.keybinds.talk_note()
        };
        let empty = key.is_empty();
        let button =
            super::keybinds::record_button(theme, super::keybinds::Target::Talk, recording, empty);
        let delay = voice
            .push_to_talk_release_delay
            .unwrap_or(yapfast_core::push_to_talk::DEFAULT_RELEASE_DELAY)
            .min(yapfast_core::push_to_talk::MOST_RELEASE_DELAY);
        let shown = if delay >= 1000 {
            format!("{:.2} s", delay as f32 / 1000.0)
        } else {
            format!("{delay} ms")
        };
        [
            self.row(Key::PushToTalkKeybind)
                .hint(note)
                .end(form::buttons([
                    form::capture(theme, key, recorded, 150.0),
                    button,
                ]))
                .view(look),
            self.row(Key::PushToTalkDelay)
                .end(
                    self.end_slider(
                        slider(
                            tr("Push to talk release delay"),
                            delay,
                            yapfast_core::push_to_talk::MOST_RELEASE_DELAY,
                            |value| voice_message(Event::TalkDelay(value, false)),
                        )
                        .step(10)
                        .mark(false)
                        .shown(shown)
                        .on_release(voice_message(Event::TalkDelay(delay, true))),
                    ),
                )
                .view(look),
        ]
    }

    /// The Discord gate's sensitivity, over the microphone's level as the
    /// gate hears it. It rests, saying why, while the microphone goes out
    /// raw: the gate doesn't run then.
    fn sensitivity(self) -> Element<'a, Message> {
        let settings = self.s;
        let look = self.cx.look;
        let theme = look.theme;
        let voice = &self.cx.layout.voice;
        let row = self.row(Key::InputSensitivity).badge(self.discord_only());
        if !voice.voice_modules.processed() {
            return row
                .off(Some(
                    tr("Off while your microphone goes out raw or in stereo: voice activity sends all the time."),
                ))
                .view(look);
        }
        let decibels = voice
            .input_sensitivity
            .unwrap_or(yapfast_core::noise::DEFAULT_SENSITIVITY as i32)
            .clamp(-80, 0);
        // The gate's level and whether it sends, read as they're drawn,
        // twenty times a second: no message, no view.
        let gate = settings.voice.gate.as_ref();
        let inks = GateInks {
            live: theme.live,
            loud: theme.loud,
            danger: theme.danger,
            field: theme.button_default,
        };
        let meter = crate::widgets::gauge(METER_EVERY, move |renderer, bounds| {
            let level = gate.map_or(-100.0, |gate| gate.level().max(-100.0));
            gate_level(renderer, bounds, level, inks);
        })
        .height(18);
        let sending = move || gate.is_some_and(yapfast_core::discord_audio::GateMeter::sending);
        let (live, muted) = (theme.live, theme.muted);
        let sending_line = crate::widgets::live_text(METER_EVERY, move || {
            if sending() {
                tr("Sending")
            } else {
                tr("Not sending")
            }
            .to_owned()
        })
        .size(13)
        .font(SEMIBOLD)
        .ink(move || if sending() { live } else { muted });
        let knob = theme.text;
        let track = iced::widget::slider(0..=80u32, (decibels + 80) as u32, |value| {
            voice_message(Event::Sensitivity(value, false))
        })
        .on_release(voice_message(Event::Sensitivity(
            (decibels + 80) as u32,
            true,
        )))
        .height(18)
        .style(move |_, _| iced::widget::slider::Style {
            rail: iced::widget::slider::Rail {
                backgrounds: (Color::TRANSPARENT.into(), Color::TRANSPARENT.into()),
                width: 8.0,
                border: iced::Border::default(),
            },
            handle: iced::widget::slider::Handle {
                shape: iced::widget::slider::HandleShape::Circle { radius: 7.0 },
                background: knob.into(),
                border_width: 0.0,
                border_color: Color::TRANSPARENT,
            },
        });
        let trouble = if !yapfast_core::discord_audio::AVAILABLE {
            Some(tr(
                "Discord voice and its level aren't available on this system yet.",
            ))
        } else if settings
            .voice
            .gate
            .as_ref()
            .is_some_and(|gate| gate.failed())
        {
            Some(tr(
                "Yapfast can't read this microphone. Check that it's connected, or choose another.",
            ))
        } else {
            None
        };
        let row = match trouble {
            Some(trouble) => row.hint(trouble),
            None => row,
        };
        row.end(
            iced::widget::row![
                sending_line,
                text(format!("{decibels} dB"))
                    .size(13)
                    .font(SEMIBOLD)
                    .color(theme.text),
            ]
            .spacing(10),
        )
        .below(iced::widget::stack![meter, track])
        .view(look)
    }

    /// Discord's mic test: its button over a meter of notches lit to the
    /// microphone's level, read as it's drawn, whether the test plays or
    /// not; while it plays back, what it hears under them.
    fn mic_test(self) -> Element<'a, Message> {
        let settings = self.s;
        let look = self.cx.look;
        let theme = look.theme;
        let testing = settings.voice.testing;
        let button = action(
            theme,
            if testing {
                tr("Stop testing")
            } else {
                tr("Let's check")
            },
            Kind::Primary,
            Some(voice_message(Event::MicTest)),
        )
        .small();
        let mut row = self.row(Key::MicTest).end(button);
        let gate = settings.voice.gate.as_ref();
        let (lit, unlit) = (theme.live, theme.button_default);
        let meter = crate::widgets::gauge(METER_EVERY, move |renderer, bounds| {
            let level = gate.map_or(-100.0, |gate| gate.level().max(-100.0));
            notches(renderer, bounds, level, lit, unlit);
        })
        .height(24);
        if !testing {
            if crate::call::voice_ready(&self.cx.state.voice) {
                row = row.hint(tr(
                    "You'll be muted and deafened in your call while you test.",
                ));
            }
            return row.below(meter).view(look);
        }
        // Discord's captions, the failures first.
        let said = move || -> (&'static str, &'static str) {
            match gate {
                None => ("", ""),
                Some(gate) if gate.failed() => (
                    tr("Yapfast can't read this microphone."),
                    tr("Check that it's connected, or choose another."),
                ),
                Some(gate) if gate.playback_failed() => (
                    tr("Yapfast can't play your voice back."),
                    tr("Check your speakers, or choose others."),
                ),
                Some(gate) if gate.no_input() => (
                    tr("Yapfast isn't detecting any input from your mic."),
                    tr("Please check that you've selected the right input device."),
                ),
                Some(_) => (tr("Playing back your beautiful voice"), ""),
            }
        };
        // Trouble reads in the text's colour, the playing back quieter.
        let trouble = move || !said().1.is_empty();
        let (text_ink, quiet) = (theme.text, theme.muted);
        let caption = crate::widgets::live_text(METER_EVERY, move || said().0.to_owned())
            .size(12)
            .font(SEMIBOLD)
            .ink(move || if trouble() { text_ink } else { quiet });
        let advice = crate::widgets::live_text(METER_EVERY, move || said().1.to_owned())
            .size(12)
            .color(quiet);
        row.below(
            column![meter, caption, advice]
                .spacing(4)
                .width(Length::Fill),
        )
        .view(look)
    }
}

/// The mic test's meter: notches across `bounds`, lit up to the
/// microphone's `level` (dB, -100 to 0), as Discord's.
fn notches(
    renderer: &mut crate::widgets::Renderer,
    bounds: iced::Rectangle,
    level: f32,
    lit: Color,
    unlit: Color,
) {
    use iced::advanced::{Renderer as _, renderer::Quad};
    const WIDTH: f32 = 4.0;
    const GAP: f32 = 4.0;
    let count = ((bounds.width + GAP) / (WIDTH + GAP)).floor().max(1.0) as usize;
    let shown = ((level + 100.0) / 100.0).clamp(0.0, 1.0);
    for index in 0..count {
        let on = (index as f32 + 0.5) / count as f32 <= shown;
        renderer.fill_quad(
            Quad {
                bounds: iced::Rectangle {
                    x: bounds.x + index as f32 * (WIDTH + GAP),
                    width: WIDTH,
                    ..bounds
                },
                border: iced::border::rounded(2),
                ..Default::default()
            },
            if on { lit } else { unlit },
        );
    }
}

fn voice_message(event: Event) -> Message {
    crate::app::settings(SettingsEvent::Voice(event))
}

fn pref_message(pref: Pref) -> Message {
    crate::app::settings(SettingsEvent::Pref(pref))
}

/// The gate meter's colours: green up to -18 dB, orange to -6 dB, red
/// above, on the field's ground.
#[derive(Clone, Copy)]
struct GateInks {
    live: Color,
    loud: Color,
    danger: Color,
    field: Color,
}

/// The gate's `level` (dB, -80 to 0): an 8 px bar across the middle of
/// `bounds`.
fn gate_level(
    renderer: &mut crate::widgets::Renderer,
    bounds: iced::Rectangle,
    level: f32,
    inks: GateInks,
) {
    use iced::advanced::{Renderer as _, renderer::Quad};
    let at = |decibels: f32| ((decibels + 80.0) / 80.0).clamp(0.0, 1.0);
    let (orange, red, shown) = (at(-18.0), at(-6.0), at(level));
    let bar = iced::Rectangle {
        y: bounds.y + (bounds.height - 8.0) / 2.0,
        height: 8.0,
        ..bounds
    };
    let mut fill = |from: f32, to: f32, color: Color| {
        if to > from {
            renderer.fill_quad(
                Quad {
                    bounds: iced::Rectangle {
                        x: bar.x + from * bar.width,
                        width: (to - from) * bar.width,
                        ..bar
                    },
                    ..Default::default()
                },
                color,
            );
        }
    };
    fill(0.0, 1.0, inks.field);
    fill(0.0, shown.min(orange), inks.live);
    fill(orange, shown.min(red), inks.loud);
    fill(red, shown, inks.danger);
}
