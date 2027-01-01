//! Settings' pages of switches and choices: My account, Messages,
//! Accessibility, Notifications, Sounds, Advanced, About, Discord and Game
//! Activity; and what their preferences do when changed.

use iced::{
    Alignment, Element, Length, Padding,
    widget::{column, container, row, text},
};
use yapfast_core::{
    application::Action,
    i18n::Language,
    sounds::{Sound, SoundSet},
    themes::media::SoundSlot,
};

use super::{Event, Key, Page, Settings};
use crate::{
    app::Message,
    ctx::{Cx, Pref as Shown, Request},
    desktop::Autostart,
    fonts::BOLD,
    layout::{Animate, AnimationKind},
};

mod about;
mod accessibility;
pub(super) use accessibility::choose_reduced_motion;
pub use accessibility::system_motion;
mod account;
pub(super) use account::{BLOCKED_STEP, USERNAME_FIELD};
mod advanced;
mod connected_apps;
pub use connected_apps::{AppsEvent, AppsView};
mod discord;
mod games;
pub use games::{block_game, open_detected_games_menu};
mod language_time;
mod messages;
mod notifications;
mod overlay;
mod plugins;
pub(super) mod profiles;
mod streamer;
#[cfg(all(test, feature = "plugins"))]
pub use plugins::BringEvent;
#[cfg(all(test, feature = "plugins"))]
pub use plugins::DevTab;
#[cfg(all(test, feature = "plugins"))]
pub use plugins::MarketSort;
pub use plugins::PluginEvent;
pub(super) use plugins::PluginPage;
#[cfg(feature = "plugins")]
pub use plugins::Tab;
#[cfg(feature = "plugins")]
pub(in crate::settings) use plugins::URL_FIELD as PLUGIN_URL_FIELD;
#[cfg(feature = "plugins")]
pub(in crate::settings) use plugins::plugin_dialog;
#[cfg(feature = "plugins")]
pub use plugins::{found_row, found_settings, reveal as reveal_setting};
#[cfg(feature = "plugins")]
pub use plugins::{page_pictures, search_field};
pub(super) mod sounds;
mod window;
pub use sounds::entrance_pictures;

/// The choices of Accessibility's animations, in the order they show.
const ANIMATES: [Animate; 4] = [
    Animate::Focused,
    Animate::Always,
    Animate::Never,
    Animate::Hover,
];

/// A preference changed, by a switch, a choice or a slider (with whether
/// the slider was let go, when it's kept).
#[derive(Clone, Debug)]
pub enum Pref {
    /// None follows the system.
    Language(Option<Language>),
    TimeFormat(Option<bool>),
    Seconds(bool),
    DateFormat(usize),
    /// Accessibility's text size in chat, in pixels, as it's dragged; and
    /// kept, as the slider is let go.
    TextPx(u8),
    KeepTextPx,
    Animate(usize),
    AnimateKind(AnimationKind, bool),
    ReducedMotion(bool),
    ScrollSpeed(usize),
    /// Accessibility's Chat Message Display: Compact, or Default.
    CompactDisplay(bool),
    /// Space Between Message Groups, in pixels, as its slider moves;
    /// none, the display's own again.
    GroupSpacing(Option<u8>),
    /// Messages' Show user avatars, in Compact.
    CompactAvatars(bool),
    SyncReducedMotion(bool),
    /// Accessibility's Smooth scrolling; none follows reduced motion.
    SmoothScroll(Option<bool>),
    KineticScroll(bool),
    LinkPreviews(bool),
    CollapseLong(bool),
    PeekChannels(bool),
    ReactionDigits(bool),
    DmSearchSwitcher(bool),
    BoostGems(bool),
    BoostGoal(bool),
    PlainFolderIcons(bool),
    MentionColours(bool),
    ShareTyping(bool),
    ReplyPing(bool),
    StripTracking(bool),
    SplitLongMessages(bool),
    Notifications(bool),
    NotificationText(bool),
    FlashTaskbar(bool),
    SoundInCurrentChannel(bool),
    SoundSet(usize),
    SoundVolume(u32, bool),
    AdjustEach(bool),
    EachSound(usize, u32, bool),
    GpuRendering(bool),
    GpuEncoding(bool),
    GpuDecoding(bool),
    EnhancedLivePreview(bool),
    HideShareCursor(bool),
    CloseToTray(bool),
    MultipleWindows(bool),
    LogLevel(yapfast_core::logging::LogLevel),
    DeveloperMode(bool),
    ShowHiddenChannels(bool),
    SyncReads(bool),
    ShowIdle(bool),
    HideBlocked(bool),
    /// Game Overlay: on, how solid it is over a game (as dragged, then
    /// kept), what shows there, and whether a game has it, by its id.
    Overlay(bool),
    OverlayOpacity(u8, bool),
    OverlayVoiceScale(u8, bool),
    OverlayGamesOnly(bool),
    OverlaySpeaking(bool),
    OverlayMessages(bool),
    OverlayGame(String, bool),
    CheckUpdates(bool),
    Nightlies(bool),
    OpenOnStartup(bool),
    StartMinimized(bool),
    DiscordLinks(bool),
    SystemTitleBar(bool),
    /// Appearance's Submenus.
    SubmenusBeside(bool),
    SubmenusSlide(bool),
    DiscordBar(bool),
    SeeThrough(See),
    Network(Net),
}

/// Appearance's See-through settings. The sliders' values show as they're
/// dragged and are kept, and the window made again if it must be, once
/// they're let go.
#[derive(Clone, Debug)]
pub enum See {
    /// The theme's window look, or the person's own.
    Follow(bool),
    Amount(u8),
    Tint(u8),
    Let,
    Look(usize),
    Edges(bool),
    Grain(bool),
    EachPane(bool),
    Backdrop(usize),
}

/// Advanced's Network settings: what they say as they're typed or dragged.
#[derive(Clone, Debug)]
pub enum Net {
    Prime(bool),
    Packets(String),
    Extra(String),
    Delay(u32),
    Proxy(String),
}

/// What the "Change your username" dialog holds while open; `submitted`
/// once Done sent it, so the dialog closes when Discord takes it.
#[derive(Clone, Debug, Default)]
pub struct UsernameDraft {
    pub username: String,
    pub password: String,
    pub submitted: bool,
}

/// My account's and the Discord page's buttons.
#[derive(Clone, Debug)]
pub enum AccountEvent {
    Reconnect,
    CustomStatus,
    EditUsername,
    CancelUsername,
    UsernameInput(String),
    PasswordInput(String),
    SaveUsername,
    SignOut,
    Unlink,
    Unblock(String),
    MoreBlocked,
    Unignore(String),
    MoreIgnored,
    Open(&'static str),
}

/// Game Activity's draft: the executable and name being written, the game
/// being edited (by its place), and whether the last save was refused.
#[derive(Default)]
pub struct GameDraft {
    pub executable: String,
    pub name: String,
    pub editing: Option<usize>,
    pub invalid: bool,
    /// What is being written to add to the games never shown, and whether the
    /// last try was refused.
    pub blocked: String,
    pub blocked_invalid: bool,
}

/// The Game Activity fields an executable can be browsed for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameField {
    /// A custom game's executable.
    Custom,
    /// A program never shown as a game.
    Blocked,
}

#[derive(Clone, Debug)]
pub enum GameEvent {
    Show(bool),
    History(String, bool),
    Executable(String),
    Name(String),
    /// The system's file dialog opens to choose an executable for a field,
    /// and what it gave: the executable as kept (`games::picked_executable`).
    Browse(GameField),
    Picked(GameField, String),
    Edit(usize),
    Remove(usize),
    Save,
    Cancel,
    /// What the games never shown field says, adding it to them, and taking
    /// one out (by its place).
    Blocked(String),
    Block,
    Unblock(usize),
    /// The detected games' menu opens, to choose one never shown.
    Detected,
    /// A listed game's switch: hidden, or allowed to show again (by its
    /// place).
    ToggleBlocked(usize),
}

fn pref(pref: Pref) -> Message {
    crate::app::settings(Event::Pref(pref))
}

impl Settings {
    pub(in crate::settings) fn pref(&mut self, pref: Pref, cx: &mut Cx<'_>) {
        let prefs = &mut cx.layout.prefs;
        match pref {
            Pref::Language(language) => {
                let chosen = language.map(Language::code);
                self.open = None;
                prefs.interface_language = chosen.map(str::to_owned);
                // Every text, and the order and words of dates and times.
                prefs.apply_language();
                cx.keep("interface_language", chosen);
                cx.request(Request::Changed(Shown::Language));
            }
            Pref::LogLevel(level) => {
                self.open = None;
                prefs.log_level = Some(level);
                yapfast_core::logging::set_desktop_level(level);
                cx.keep("log_level", level);
            }
            Pref::TimeFormat(choice) => {
                prefs.twelve_hour_clock = choice;
                prefs.apply_clock();
                cx.keep("twelve_hour_clock", choice);
                cx.request(Request::Changed(Shown::Clock));
            }
            Pref::Seconds(on) => {
                prefs.clock_seconds = on;
                cx.keep("clock_seconds", on);
                cx.request(Request::Changed(Shown::Clock));
            }
            Pref::DateFormat(index) => {
                self.open = None;
                prefs.date_format = Some(index as i32);
                prefs.apply_clock();
                cx.keep("date_format", index);
                cx.request(Request::Changed(Shown::Clock));
            }
            Pref::TextPx(px) => {
                let px = crate::layout::nearest_text_size(px);
                if prefs.text_px() != px {
                    prefs.chat_text_size = Some(px);
                    cx.request(Request::Changed(Shown::Rows));
                }
            }
            // Kept as it's let go; the drag only shows it.
            Pref::KeepTextPx => {
                if let Some(px) = prefs.chat_text_size {
                    cx.keep("chat_text_size", px);
                }
            }
            Pref::Animate(index) => {
                self.open = None;
                let animate = ANIMATES[index.min(ANIMATES.len() - 1)];
                prefs.animate = animate;
                cx.keep("animate", animate);
                // Chosen again: reduced motion no longer stills them.
                if cx.layout.animate_stilled {
                    cx.layout.animate_stilled = false;
                    cx.keep("animate_stilled", false);
                }
            }
            Pref::AnimateKind(kind, on) => {
                let key = kind.set(prefs, on);
                cx.keep(key, on);
            }
            Pref::ScrollSpeed(index) => {
                if let Some(&speed) = crate::layout::SCROLL_SPEEDS.get(index) {
                    prefs.scroll_speed = Some(speed);
                    cx.keep("scroll_speed", speed);
                }
            }
            // A display chosen takes its own spacing again, as Discord's
            // client sets the spacing back to unset with it.
            Pref::CompactDisplay(on) => {
                let spaced = prefs.message_group_spacing.take().is_some();
                if prefs.message_display_compact != on || spaced {
                    prefs.message_display_compact = on;
                    cx.keep("message_display_compact", on);
                    if spaced {
                        cx.keep("message_group_spacing", serde_json::Value::Null);
                    }
                    cx.request(Request::Changed(Shown::Rows));
                }
            }
            Pref::GroupSpacing(px) => {
                if px.is_none_or(|px| crate::layout::GROUP_SPACINGS.contains(&px))
                    && prefs.group_spacing() != px
                {
                    prefs.message_group_spacing = px;
                    cx.keep("message_group_spacing", px);
                    cx.request(Request::Changed(Shown::Rows));
                }
            }
            Pref::CompactAvatars(on) => {
                prefs.display_compact_avatars = on;
                cx.keep("display_compact_avatars", on);
                cx.request(Request::Changed(Shown::Rows));
            }
            Pref::ReducedMotion(on) => accessibility::choose_reduced_motion(cx, on),
            Pref::SyncReducedMotion(on) => accessibility::sync_reduced_motion(cx, on),
            Pref::SmoothScroll(on) => {
                // Chosen as reduced motion has it anyway, it follows that.
                let follows = !cx.layout.reduced_motion();
                cx.layout.smooth_scroll = on.filter(|on| *on != follows);
                cx.keep("smooth_scroll", cx.layout.smooth_scroll);
            }
            Pref::KineticScroll(on) => {
                cx.layout.kinetic_scroll = on;
                cx.keep("kinetic_scroll", on);
            }
            Pref::LinkPreviews(on) => {
                prefs.link_previews = Some(on);
                cx.keep("link_previews", on);
                cx.request(Request::Changed(Shown::Rows));
            }
            Pref::CollapseLong(on) => {
                cx.layout.collapse_long = on;
                cx.keep("collapse_long", on);
                cx.request(Request::Changed(Shown::Rows));
            }
            Pref::PeekChannels(on) => {
                cx.layout.peek_channels = on;
                cx.keep("peek_channels", on);
            }
            Pref::ReactionDigits(on) => {
                cx.layout.reaction_digits = on;
                cx.keep("reaction_digits", on);
            }
            Pref::DmSearchSwitcher(on) => {
                cx.layout.dm_search_switcher = on;
                cx.keep("dm_search_switcher", on);
            }
            Pref::BoostGems(on) => {
                prefs.boost_gems = Some(on);
                cx.keep("boost_gems", on);
                cx.request(Request::Changed(Shown::Roster));
            }
            Pref::BoostGoal(on) => {
                prefs.boost_goal = Some(on);
                cx.keep("boost_goal", on);
                cx.request(Request::Changed(Shown::Sidebar));
            }
            Pref::PlainFolderIcons(on) => {
                prefs.plain_folder_icons = on;
                cx.keep("plain_folder_icons", on);
                cx.request(Request::Changed(Shown::Sidebar));
            }
            Pref::MentionColours(on) => {
                prefs.mention_colours = Some(on);
                cx.keep("mention_colours", on);
            }
            Pref::ShareTyping(on) => {
                prefs.share_typing = Some(on);
                cx.client.share_typing = on;
                cx.keep("share_typing", on);
            }
            Pref::ReplyPing(on) => {
                prefs.reply_ping = Some(on);
                cx.keep("reply_ping", on);
                cx.dispatch(Action::ReplyPing(on));
            }
            Pref::StripTracking(on) => {
                prefs.strip_tracking = Some(on);
                cx.keep("strip_tracking", on);
                cx.dispatch(Action::StripTracking(on));
            }
            Pref::SplitLongMessages(on) => {
                prefs.split_long_messages = on;
                cx.keep("split_long_messages", on);
                cx.dispatch(Action::SplitLongMessages(on));
            }
            Pref::Notifications(on) => {
                prefs.notifications = Some(on);
                cx.keep("notifications", on);
            }
            Pref::NotificationText(on) => {
                prefs.notification_text = Some(on);
                cx.keep("notification_text", on);
            }
            Pref::FlashTaskbar(on) => {
                prefs.flash_taskbar = Some(on);
                cx.keep("flash_taskbar", on);
            }
            Pref::SoundInCurrentChannel(on) => {
                prefs.sound_in_current_channel = on;
                cx.keep("sound_in_current_channel", on);
            }
            Pref::SoundSet(index) => {
                self.open = None;
                let voice = &mut cx.layout.voice;
                // Discord's sounds come after the instruments, whose choice
                // stays for when they're removed.
                let set = SoundSet::ALL.get(index).copied();
                voice.sound_set = set.unwrap_or(voice.sound_set);
                voice.discord_sounds = set.is_none();
                voice.apply_rings();
                let (instrument, discords) = (voice.sound_set, voice.discord_sounds);
                cx.keep("sound_set", instrument);
                cx.keep("discord_sounds", discords);
                let voice = &cx.layout.voice;
                let gain = voice.sound_gain(Sound::Join);
                let speaker = cx.state().voice.speaker.as_deref();
                match voice.discords_file(SoundSlot::of_sound(Sound::Join)) {
                    Some(file) => yapfast_core::sounds::play_file(file, gain, speaker),
                    None => yapfast_core::sounds::play(instrument, Sound::Join, gain, speaker),
                }
            }
            Pref::SoundVolume(value, done) => {
                cx.layout.voice.sound_volume = Some(value.min(200) as u8);
                if done {
                    cx.keep("sound_volume", value.min(200));
                    try_sound(cx, Sound::Message);
                }
            }
            Pref::AdjustEach(on) => {
                cx.layout.voice.adjust_each_sound = on;
                cx.keep("adjust_each_sound", on);
            }
            Pref::EachSound(index, value, done) => {
                let Some(&sound) = Sound::ALL.get(index) else {
                    return;
                };
                let each = &mut cx.layout.voice.each_sound;
                // One that follows another keeps its own 100%.
                if value >= 100 && sound.follows().is_none() {
                    each.remove(&sound);
                } else {
                    each.insert(sound, value.min(100) as u8);
                }
                if done {
                    cx.keep("each_sound", &cx.layout.voice.each_sound);
                    try_sound(cx, sound);
                }
            }
            Pref::GpuRendering(on) => {
                prefs.gpu_rendering = on;
                cx.keep("gpu_rendering", on);
            }
            Pref::GpuEncoding(on) => {
                cx.layout.voice.gpu_encoding = Some(on);
                yapfast_core::stream_worker::set_hardware_encoding(on);
                cx.keep("gpu_encoding", on);
            }
            Pref::GpuDecoding(on) => {
                cx.layout.voice.gpu_decoding = Some(on);
                yapfast_core::stream_worker::set_hardware_decoding(on);
                cx.keep("gpu_decoding", on);
            }
            Pref::EnhancedLivePreview(on) => {
                cx.layout.voice.enhanced_live_preview = on;
                yapfast_core::stream_worker::set_enhanced_preview(on);
                cx.keep("enhanced_live_preview", on);
            }
            Pref::HideShareCursor(on) => {
                cx.layout.voice.hide_share_cursor = on;
                yapfast_core::stream_worker::set_hide_cursor(on);
                cx.keep("hide_share_cursor", on);
            }
            Pref::CloseToTray(on) => {
                prefs.close_to_tray = Some(on);
                cx.keep("close_to_tray", on);
            }
            Pref::MultipleWindows(on) => {
                prefs.multiple_windows = on;
                cx.keep("multiple_windows", on);
            }
            Pref::DeveloperMode(on) => {
                cx.layout.developer_mode = on;
                cx.keep("developer_mode", on);
            }
            Pref::ShowHiddenChannels(on) => {
                prefs.show_hidden_channels = on;
                cx.keep("show_hidden_channels", on);
                cx.dispatch(Action::ShowHiddenChannels(on));
            }
            Pref::SyncReads(on) => {
                prefs.sync_discord_reads = Some(on);
                cx.keep("sync_discord_reads", on);
                cx.dispatch(Action::SyncDiscordReads(on));
            }
            Pref::ShowIdle(on) => {
                prefs.show_idle = Some(on);
                cx.keep("show_idle", on);
                cx.request(Request::Changed(Shown::Idle));
            }
            Pref::HideBlocked(on) => {
                cx.layout.hide_blocked = on;
                cx.keep("hide_blocked", on);
                cx.dispatch(Action::HideBlocked(on));
            }
            Pref::Overlay(on) => {
                cx.layout.overlay.on = on;
                if on {
                    crate::overlay::give_shortcut(cx);
                }
                cx.request(Request::Changed(Shown::Keybinds));
                crate::overlay::keep(cx);
            }
            Pref::OverlayOpacity(opacity, done) => {
                cx.layout.overlay.opacity = opacity.clamp(crate::overlay::OPACITY_LEAST, 100);
                if done {
                    crate::overlay::keep(cx);
                }
            }
            Pref::OverlayVoiceScale(scale, done) => {
                cx.layout.overlay.voice_scale = scale.clamp(
                    crate::overlay::VOICE_SCALE_LEAST,
                    crate::overlay::VOICE_SCALE_MOST,
                );
                if done {
                    crate::overlay::keep(cx);
                }
            }
            Pref::OverlayGamesOnly(on) => {
                cx.layout.overlay.games_only = on;
                crate::overlay::keep(cx);
            }
            Pref::OverlaySpeaking(on) => {
                cx.layout.overlay.speaking_only = on;
                crate::overlay::keep(cx);
            }
            Pref::OverlayMessages(on) => {
                cx.layout.overlay.messages = on;
                crate::overlay::keep(cx);
            }
            Pref::OverlayGame(id, on) => {
                for game in &mut cx.layout.overlay.games {
                    if game.id == id {
                        game.off = !on;
                    }
                }
                crate::overlay::keep(cx);
            }
            Pref::CheckUpdates(on) => {
                prefs.check_for_updates = on;
                cx.keep("check_for_updates", on);
                if on {
                    cx.request(Request::LookForUpdates(true));
                }
            }
            Pref::Nightlies(on) => {
                prefs.update_nightlies = on;
                cx.keep("update_nightlies", on);
            }
            Pref::OpenOnStartup(on) => {
                set_autostart(match on {
                    false => Autostart::Off,
                    true if prefs.start_minimized => Autostart::Tray,
                    true => Autostart::Window,
                });
                self.read_platform_choices(cx);
            }
            Pref::StartMinimized(on) => {
                prefs.start_minimized = on;
                cx.keep("start_minimized", on);
                // Greyed out while the entry is off; one turned off since
                // Settings read it stays off, keeping the choice for later.
                let entry = crate::desktop::desktop().autostart();
                if entry.is_some_and(|entry| entry != Autostart::Off) {
                    set_autostart(if on {
                        Autostart::Tray
                    } else {
                        Autostart::Window
                    });
                }
                self.read_platform_choices(cx);
            }
            Pref::DiscordLinks(on) => {
                let root = cx.client.root();
                match crate::desktop::desktop().set_discord_links(root, on) {
                    Ok(()) => {
                        tracing::info!(
                            discord_links = on,
                            "requested Discord link handling change"
                        );
                    }
                    Err(error) => tracing::warn!(%error, "could not change Discord link handling"),
                }
                self.read_platform_choices(cx);
            }
            Pref::SystemTitleBar(on) => {
                cx.layout.system_title_bar = Some(on);
                cx.keep("system_title_bar", on);
                cx.request(Request::TitleBar(on));
            }
            Pref::SubmenusBeside(on) => {
                self.open = None;
                cx.layout.submenus_beside = Some(on);
                cx.keep("submenus_beside", on);
            }
            Pref::SubmenusSlide(on) => {
                cx.layout.submenus_slide = Some(on);
                cx.keep("submenus_slide", on);
            }
            Pref::DiscordBar(on) => {
                cx.layout.discord_bar = Some(on);
                cx.keep("discord_bar", on);
                cx.request(Request::DiscordBar(on));
            }
            Pref::SeeThrough(change) => see_through(cx, change),
            Pref::Network(change) => {
                let network = &mut cx.layout.network;
                match change {
                    Net::Prime(on) => network.voice_prime = on,
                    Net::Packets(text) => network.prime_packets = Some(text),
                    Net::Extra(text) => network.prime_extra = text,
                    Net::Delay(ms) => network.prime_delay_ms = Some(ms),
                    Net::Proxy(text) => network.proxy = text,
                }
                // Priming counts from the next call joined; the proxy from
                // the next start, as the connections are made then.
                network.apply_prime();
                let network = cx.layout.network.clone();
                cx.keep("network", network);
            }
        }
        cx.touch();
    }
}

/// A See-through setting changed: the grounds shown again with it, and,
/// once it's chosen (a slider let go), kept, with the window made again
/// or the desktop asked again for its blur.
fn see_through(cx: &mut Cx<'_>, change: See) {
    use crate::see_through::{Backdrop, Look};
    let see = &mut cx.layout.see_through;
    let settled = match change {
        See::Amount(amount) => {
            see.amount = amount.min(100);
            false
        }
        See::Tint(tint) => {
            see.tint = tint.min(100);
            false
        }
        See::Let => true,
        See::Follow(on) => {
            see.follow_theme = on;
            true
        }
        See::Look(index) => {
            see.look = Look::ALL.get(index).copied().unwrap_or_default();
            true
        }
        See::Edges(on) => {
            see.edges = on;
            true
        }
        See::Grain(on) => {
            see.grain = on;
            true
        }
        See::EachPane(on) => {
            see.each_pane = on;
            true
        }
        See::Backdrop(index) => {
            see.backdrop = Backdrop::ALL.get(index).copied().unwrap_or_default();
            true
        }
    };
    cx.request(Request::Changed(Shown::Theme));
    if settled {
        let see = cx.layout.see_through;
        cx.keep("see_through", see);
        cx.request(Request::SeeThrough);
    }
}

/// Writes how Yapfast starts at sign-in, or removes the entry.
fn set_autostart(mode: Autostart) {
    match crate::desktop::desktop().set_autostart(mode) {
        Ok(()) => tracing::info!(?mode, "starting at sign-in changed"),
        Err(error) => tracing::warn!(%error, "could not change starting at sign-in"),
    }
}

/// One of Yapfast's sounds, to try a setting, on the call's speakers.
fn try_sound(cx: &Cx<'_>, sound: Sound) {
    let voice = &cx.state().voice;
    cx.layout.voice.play_sound(sound, voice.speaker.as_deref());
}

impl<'a> Page<'a> {
    /// Sam's message, its name and the time as the clock shows it, over
    /// `lines`, in a frame: Messages' and Accessibility's previews.
    fn sample(self, lines: Vec<Element<'a, Message>>) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.prefs;
        let size = message_size(prefs);
        let twelve = prefs.twelve_hour();
        let clock = format!(
            "{}{}{}",
            if twelve { "9:41" } else { "21:41" },
            if prefs.clock_seconds { ":05" } else { "" },
            if twelve { " PM" } else { "" }
        );
        let edge = theme.line;
        let framed = move |inside: Element<'a, Message>| -> Element<'a, Message> {
            container(inside)
                .padding(16)
                .width(Length::Fill)
                .style(move |_| iced::widget::container::Style {
                    border: crate::style::edge(edge, 8.0),
                    ..Default::default()
                })
                .into()
        };
        // In Compact, as its messages: the time, the avatar if shown, the
        // name, then the words on its line, the rest under the text column.
        if prefs.message_display_compact {
            let mut lines = lines.into_iter();
            let mut first = row![
                text(clock)
                    .size(size * 0.6875)
                    .color(theme.muted)
                    .wrapping(iced::widget::text::Wrapping::None)
            ]
            .spacing(4)
            .align_y(Alignment::Center);
            if prefs.display_compact_avatars {
                first =
                    first.push(
                        self.cx
                            .avatar(None, "Sam", size.round(), size.round() / 2.0, 1.0),
                    );
            }
            first = first
                .push(text("Sam").size(size).font(BOLD).color(theme.text))
                .push(lines.next());
            let rest = column(lines)
                .spacing(3)
                .padding(Padding::ZERO.left(crate::message::COMPACT_INDENT));
            return framed(column![first, rest].spacing(3).into());
        }
        let name = row![
            text("Sam").size(size).font(BOLD).color(theme.text),
            text(clock).size(size - 3.0).color(theme.muted)
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        container(
            row![
                container(self.cx.avatar(None, "Sam", 40.0, 20.0, 1.0)).align_top(Length::Shrink),
                column(std::iter::once(name.into()).chain(lines))
                    .spacing(3)
                    .width(Length::Fill)
            ]
            .spacing(16),
        )
        .padding(16)
        .width(Length::Fill)
        .style(move |_| iced::widget::container::Style {
            border: crate::style::edge(edge, 8.0),
            ..Default::default()
        })
        .into()
    }

    /// A setting's row with a switch that flips a preference.
    pub(super) fn flip(self, key: Key, on: bool, make: fn(bool) -> Pref) -> Element<'a, Message> {
        self.switch(key, on, Some(pref(make(!on))))
            .view(self.cx.look)
    }
}

fn account_message(event: AccountEvent) -> Message {
    crate::app::settings(Event::Account(event))
}

/// Messages' text size, as Accessibility's text size in chat chose it.
pub fn message_size(prefs: &crate::layout::Prefs) -> f32 {
    f32::from(prefs.text_px())
}
