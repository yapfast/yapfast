//! Every setting Settings' pages show, in one table: its name, the card
//! and page it's on, one line saying what it does, the longer explanation
//! behind its info button, and words a search finds it by.
//!
//! The pages draw a setting's row from here (`Page::row`), the search
//! lists the rows that match ([`found`]), and a card's Reset puts back
//! those of its settings that have a default ([`restore`]). A new setting
//! gets a line in [`catalog!`], under its card, and its row on its page.
//!
//! What a page has that isn't a setting (an editor, a list, a button) is
//! a [`Place`] in [`PLACES`]: the search finds it and opens its page.

use yapfast_core::{
    application::AppState,
    i18n::{later, tr},
    noise::{DEFAULT_SENSITIVITY, Strength, Suppressor},
    push_to_talk::DEFAULT_RELEASE_DELAY,
    themes::Performance,
    voice_modules::{DEFAULT_KBPS, LEAST_KBPS},
};

use super::{
    Event, Section,
    appearance::{Cosmetic, Event as Look},
    desktop_icons::Event as DesktopIcon,
    pages::Pref,
    theme_marketplace::Tab,
    voice::Event as Voice,
};
use crate::layout::{Animate, AnimationKind, DEFAULT_TEXT_SIZE, InputMode, Layout, SCROLL_SPEEDS};

/// A card of a settings page: a titled group of settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Card {
    Devices,
    Input,
    Processing,
    Video,
    VoiceAdvanced,
    Sounds,
    Soundboard,
    MessageDisplay,
    MessageSending,
    MessageShortcuts,
    Notifications,
    Language,
    DateTime,
    Reading,
    Density,
    Motion,
    Animations,
    Theme,
    Font,
    Text,
    Menus,
    Sidebar,
    People,
    ThemeApplied,
    ThemeMotion,
    AppIcon,
    TitleBar,
    SeeThrough,
    Startup,
    Performance,
    Network,
    Developer,
    DiscordSync,
    Games,
    Overlay,
    OverlayDisplay,
    OverlayGames,
    Updates,
}

impl Card {
    /// The card's title on its page.
    pub fn title(self) -> &'static str {
        match self {
            Card::Devices => later("Devices"),
            Card::Input => later("Input"),
            Card::Processing => later("Voice processing"),
            Card::Video => later("Video and streams"),
            Card::VoiceAdvanced => later("Advanced"),
            Card::Network => later("Network"),
            Card::Sounds => later("Sounds"),
            Card::Soundboard => later("Soundboard"),
            Card::MessageDisplay => later("Display"),
            Card::MessageSending => later("Sending"),
            Card::MessageShortcuts => later("Shortcuts"),
            Card::Notifications => later("Desktop notifications"),
            Card::Language => later("App language"),
            Card::DateTime => later("Date and time"),
            Card::Reading => later("Reading"),
            Card::Density => later("Visual density"),
            Card::Motion => later("Motion"),
            Card::Animations => later("Moving pictures"),
            Card::Theme => later("Theme"),
            Card::Font => later("Font"),
            Card::Text => later("Text"),
            Card::Menus => later("Menus"),
            Card::Sidebar => later("Sidebar and member list"),
            Card::People => later("Other people's profiles"),
            Card::ThemeApplied => later("Applied theme"),
            Card::ThemeMotion => later("Performance and motion"),
            Card::AppIcon => later("Icons"),
            Card::TitleBar => later("Title bar"),
            Card::SeeThrough => later("Transparency"),
            Card::Startup => later("Starting and closing"),
            Card::Performance => later("Performance"),
            Card::Developer => later("Developer"),
            Card::DiscordSync => later("Privacy and sync"),
            Card::Games => later("Sharing"),
            Card::Overlay => later("Overlay"),
            Card::OverlayDisplay => later("Over a game"),
            Card::OverlayGames => later("Games"),
            Card::Updates => later("Updates"),
        }
    }

    /// The page it's on.
    pub fn section(self) -> Section {
        match self {
            Card::Devices | Card::Input | Card::Processing | Card::Video | Card::VoiceAdvanced => {
                Section::Voice
            }
            Card::Sounds | Card::Soundboard => Section::Sounds,
            Card::MessageDisplay | Card::MessageSending | Card::MessageShortcuts => {
                Section::Messages
            }
            Card::Notifications => Section::Notifications,
            Card::Language | Card::DateTime => Section::LanguageTime,
            Card::Reading | Card::Density | Card::Motion | Card::Animations => {
                Section::Accessibility
            }
            Card::Theme | Card::Font | Card::Text | Card::Menus | Card::Sidebar | Card::People => {
                Section::Appearance
            }
            Card::ThemeApplied | Card::ThemeMotion => Section::Themes,
            Card::AppIcon | Card::TitleBar | Card::SeeThrough | Card::Startup => Section::Window,
            Card::Performance | Card::Network | Card::Developer => Section::Advanced,
            Card::DiscordSync => Section::Discord,
            Card::Games => Section::Games,
            Card::Overlay | Card::OverlayDisplay | Card::OverlayGames => Section::Overlay,
            Card::Updates => Section::About,
        }
    }

    /// Folded until opened: the settings few people change.
    pub fn folds(self) -> bool {
        matches!(self, Card::VoiceAdvanced | Card::Network)
    }
}

/// A setting as the table has it.
pub struct Entry {
    pub key: Key,
    pub card: Card,
    pub label: &'static str,
    /// One line saying what it does.
    pub hint: &'static str,
    /// The rest, behind the row's info button.
    pub more: &'static str,
    /// Words a search finds it by, besides its own.
    pub words: &'static str,
}

/// The settings (`Key`) and their table (`CATALOG`), in one order.
macro_rules! catalog {
    ($($key:ident in $card:ident: $label:expr, $hint:expr, $more:expr, $words:expr;)*) => {
        /// A setting: one row of a settings page.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Key {
            $($key),*
        }

        /// Every setting, in its page's order; `Key as usize` is its place.
        pub const CATALOG: &[Entry] = &[
            $(Entry {
                key: Key::$key,
                card: Card::$card,
                label: $label,
                hint: $hint,
                more: $more,
                words: $words,
            }),*
        ];
    };
}

catalog! {
    // Voice & Video.
    Microphone in Devices: later("Microphone"), "", "", "input device mic";
    MicrophoneVolume in Devices: later("Microphone volume"), later("How loud calls send your microphone."), "", "input gain";
    Speakers in Devices: later("Speakers"), "", "", "output device headphones";
    SpeakerVolume in Devices: later("Speaker volume"), later("How loud calls play."), "", "output";
    MicTest in Devices: later("Mic test"),
        later("Plays your voice back to you, with your noise suppression and volumes."),
        later("Wear headphones, or it echoes."),
        "microphone check playback";
    InputMode in Input: later("Input mode"),
        later("Voice activity sends when you speak. Push to talk sends while you hold a key."),
        "", "ptt";
    InputSensitivity in Input: later("Input sensitivity"),
        later("Yapfast sends your voice when it's louder than the handle."),
        later("Other sounds are sent when they're 18 dB louder still. The bar is your microphone after noise suppression and at its volume, as Yapfast hears it to decide."),
        "voice activity gate threshold level";
    PushToTalkKeybind in Input: later("Push to talk keybind"), later("The keys you hold while you talk."), "", "ptt shortcut";
    PushToTalkDelay in Input: later("Push to talk release delay"),
        later("How long your microphone keeps sending after you let go of the key."),
        later("A short delay keeps the end of a word from being cut off."),
        "ptt";
    UnmuteOnJoin in Input: later("Turn on your microphone when you join a call"),
        later("Off, you join muted and unmute when you're ready."), "", "mute";
    NoiseSuppression in Processing: later("Noise suppression"),
        later("Takes background noise out of your microphone."),
        if Suppressor::choices().len() == 3 {
            later("DeepFilterNet also takes out typing and other sudden noise. RNNoise uses less processing. Off sends your microphone as it is, for a quiet room. A call going on switches straight away.")
        } else {
            ""
        },
        "deepfilternet rnnoise krisp background";
    NoiseStrength in Processing: later("Noise suppression strength"),
        later("How much of the noise it takes out."),
        later("Full takes out the most noise, but can cut off giggles and breathy laughs. Medium and Light leave a little of the room's sound in, which can sound more natural, and let a little more noise through."),
        "full medium light";
    LevelVoice in Processing: later("Even out your voice"),
        later("Keeps your voice steady as you lean towards the microphone or away from it."),
        later("Whispers and shouts still come through as they are."),
        "automatic gain control agc leveling";
    RoomEcho in Processing: later("Take out your room's echo"),
        later("For a bare or echoey room that makes your voice sound far away."),
        later("Uses a little more processing, and your voice goes out 10 ms later."),
        "dereverb reverb";
    Camera in Video: later("Camera"), "", "", "webcam video device";
    CameraTest in Video: later("Camera preview"), later("See what your camera shows before a call does."), "", "webcam test video";
    GpuEncoding in Video: later("Encode streams with the GPU"),
        later("Screen sharing uses the graphics card's video encoder."),
        later("It takes almost no processor time and looks better at low bitrates. Off, or without one, Yapfast encodes on the processor."),
        "hardware acceleration nvenc vaapi amf go live screen share";
    GpuDecoding in Video: later("Decode streams with the GPU"),
        later("Watching a stream uses the graphics card's video decoder."),
        later("It takes much less processor time. Off, or where the card can't decode a stream, Yapfast decodes on the processor. Applies to the next stream you watch."),
        "hardware acceleration vaapi nvdec go live watch";
    LivePreview in Video: later("Enhanced live preview quality"),
        later("Shows your own stream's preview at its resolution and frame rate."),
        later("Uses more resources and applies to the next stream."),
        "go live screen share";
    HideShareCursor in Video: later("Hide cursor when sharing"),
        later("Keeps your mouse pointer out of shared screens and windows. Applies to your next stream."),
        "", "go live screen share screenshare";
    RawMicrophone in VoiceAdvanced: later("Raw microphone"),
        later("Sends your microphone as it comes, for a mic you already process yourself."),
        if cfg!(windows) {
            later("For a mic you process with Equalizer APO and the like. Turns off echo cancellation, noise suppression, automatic gain, evening out your voice and the voice gate, so voice activity sends all the time. Push to talk still works. Turning it on also lets Windows' effects run, which Equalizer APO needs.")
        } else {
            later("For a mic you process with EasyEffects and the like. Turns off echo cancellation, noise suppression, automatic gain, evening out your voice and the voice gate, so voice activity sends all the time. Push to talk still works.")
        },
        "unprocessed easyeffects equalizer apo";
    StereoMicrophone in VoiceAdvanced: later("Stereo microphone"),
        later("Records both channels of your microphone or audio interface and sends them apart."),
        later("Yapfast's voice processing hears one channel, so stereo goes out raw. Others hear stereo in Discord's desktop app and Yapfast. The browser and phones may play it as mono."),
        "channels audio interface";
    Bitrate in VoiceAdvanced: later("Bitrate"),
        later("How much data your voice takes. Yapfast sends 128 kbps unless changed."),
        later("Discord's own app sends the channel's bitrate, 64 kbps unless the server changes it, and at most 384 kbps on a server with three boosts, which is as far as this goes."),
        "kbps quality opus";
    ConstantBitrate in VoiceAdvanced: later("Constant bitrate"),
        later("Spends the whole bitrate on every moment, quiet ones too, rather than on average."),
        "", "cbr";
    MicrophoneBoost in VoiceAdvanced: later("Microphone boost"),
        later("Raises a quiet microphone before anything else hears it."),
        later("Your microphone's volume still applies after. A boost goes past what the microphone can reach, so loud sounds clip."),
        "gain db quiet";
    PacketPriority in VoiceAdvanced: later("Quality of Service high packet priority"),
        later("Hints to your router that voice packets are high priority."),
        later("Some routers or internet service providers may misbehave when this is set. Takes effect when you rejoin the call."),
        "qos dscp router";
    WindowsEffects in VoiceAdvanced: later("Let Windows process your microphone"),
        later("Runs the effects Windows and your sound driver add to the microphone."),
        later("Such as their own noise suppression. Off, Yapfast skips them, as they can muffle your voice on top of Yapfast's. Turn it on if your microphone sounds worse without them, as some laptop microphones can."),
        "audio enhancements driver";

    // Sounds.
    SoundSet in Sounds: later("Sound set"), later("The instrument Yapfast's sounds play on."), "", "kalimba piano marimba rhodes";
    DiscordSounds in Sounds: later("Discord's sounds"),
        later("Downloads Discord's own sounds and makes them your sound set."),
        later("They come straight from Discord and take about 5 MB on this device. Sound files of your own still play in place of them while Custom sound set is on."),
        "default classic notification ringtone download";
    SoundVolume in Sounds: later("Event volume"), later("How loud sounds for messages, voice and streams play."), "", "notification sound";
    CurrentChannelSound in Sounds: later("Play a sound in the conversation you're reading"),
        later("A quiet one for each new message there. Off, only other conversations make a sound."), "", "current channel message notification";
    AdjustEachSound in Sounds: later("Adjust each sound"),
        later("Set how loud each one is, as a share of the event volume. 0% turns a sound off."), "", "mute";
    CustomSounds in Sounds: later("Custom sound set"),
        later("Play sound files of your own. Choose Custom in a sound's menu to pick its file."),
        later("WAV, Ogg, Opus and MP3 files can be up to 1 MiB, with a 4-second limit for events and a 6-second limit for call tones."),
        "upload ringtone";
    SoundboardVolume in Soundboard: later("Soundboard volume"),
        later("How loud soundboard sounds play in calls, yours and everyone else's."),
        later("Discord keeps it for all your devices."), "";
    EntranceSound in Soundboard: later("Entrance sound"),
        later("Plays to everyone in a voice channel or DM call as you join it."),
        later("Not in stage channels. A server's own sound comes before the one for all servers. Choosing one needs Nitro."),
        "join sound";

    // Messages.
    LinkPreviews in MessageDisplay: later("Show link previews"),
        later("Cards for links, videos and bots under messages. Linked pictures still show."), "", "embeds";
    CompactAvatars in MessageDisplay: later("Show user avatars"),
        later("Small avatars before names in the Compact message display."), "", "pictures";
    CollapseLong in MessageDisplay: later("Collapse long messages"),
        later("Long messages and code show their first lines, with Show more to see the rest."), "", "fold";
    BoostGems in MessageDisplay: later("Show boost gems"),
        later("A gem by the name of each member boosting their Discord server, in the member list."), "", "";
    ShareTyping in MessageSending: later("Let others see when you're typing"),
        later("Others still show here when they type."), "", "typing indicator";
    ReplyPing in MessageSending: later("Mention people you reply to"),
        later("They get notified of your reply. Switch it for one reply with @ On on the reply bar."), "", "ping";
    StripTracking in MessageSending: later("Remove tracking from links you send"),
        later("The links still go to the same page."),
        later("Takes out tags like utm_source and fbclid, and share ids from YouTube, Spotify and X."),
        "utm privacy";
    SplitLongMessages in MessageSending: later("Split long Discord messages"),
        later("Send drafts over the character limit in separate messages."), "", "automatic nitro";
    PeekChannels in MessageShortcuts: later("Peek at channels"),
        later("Hold Alt over a channel or DM to see its newest messages without opening it."),
        later("Peeking doesn't mark it read."), "preview";
    ReactionDigits in MessageShortcuts: later("Number keys for quick reactions"),
        later("With a message's menu open, 1 to 4 add the four reactions at its top."),
        later("Each is numbered in its corner."), "emoji";
    DmSearchSwitcher in MessageShortcuts: later("Search DMs with the quick switcher"),
        later("The box over the DM list opens the quick switcher instead of filtering the list."),
        later("As Discord's \"Find or start a conversation\" does."), "find conversation";

    // Notifications.
    Notifications in Notifications: later("Show desktop notifications"),
        later("For new messages while Yapfast isn't in front. Clicking one opens the conversation."), "", "";
    NotificationText in Notifications: later("Show what messages say"),
        later("Off shows only who wrote and where, for a screen others can see."), "", "privacy content";
    FlashTaskbar in Notifications: later("Flash the taskbar"),
        later("With a notification, until you come back to Yapfast."),
        later("The window's title counts mentions and DMs waiting either way."), "";

    // Language & Time.
    Language in Language: later("Language"), "", "", "locale";
    TimeFormat in DateTime: later("Time format"), later("Auto follows your system's time format."), "", "12-hour 24-hour clock";
    ClockSeconds in DateTime: later("Show seconds"), later("Include seconds in message timestamps."), "", "clock";
    DateFormat in DateTime: later("Date format"), later("The order of the day, month and year."), "", "";

    // Accessibility.
    TextSize in Reading: later("Text size in chat"), later("Adjust the size of the chat font."), "", "font zoom";
    ScrollSpeed in Reading: later("Scroll speed"),
        later("How far the mouse wheel or touchpad moves lists and message fields."), "", "wheel";
    ChatDisplay in Density: later("Chat message display"), later("Change the appearance of chat messages."),
        later("Compact puts each message on one line: the time, the name, then the text. A theme that lays messages out its own way keeps its layout."),
        "compact cozy irc";
    GroupSpacing in Density: later("Space between message groups"),
        later("Adjust the spacing between message groups."), "", "gap padding";
    ReducedMotion in Motion: later("Enable Reduced Motion"),
        later("Reduces animations, hover effects and other moving effects."),
        later("Themes' animations stay still, and animated images stop playing."), "";
    SyncReducedMotion in Motion: later("Sync with computer setting"),
        later("Reduced motion follows whether your desktop turns its animations off."), "", "";
    SmoothScroll in Motion: later("Smooth scrolling"),
        later("Lists glide as you turn the mouse wheel."),
        later("Reduced motion turns it off, but you can turn it back on here."), "wheel glide";
    KineticScroll in Motion: later("Kinetic scrolling"),
        later("Lists coast after you flick the touchpad."),
        later("Reduced motion turns it off."), "momentum inertia fling";
    Animations in Animations: later("Play animations"), later("When GIFs, stickers, emoji and other moving pictures play."), "", "gif autoplay";
    AnimateGifs in Animations: later("Animate GIFs"), "", "", "";
    AnimateStickers in Animations: later("Animate stickers"), "", "", "";
    AnimateEmoji in Animations: later("Animate emoji"), "", "", "";
    AnimateOther in Animations: later("Animate other images"), later("Such as avatars and profile banners."), "", "avatar banner";

    // Appearance.
    Theme in Theme: later("Theme"), "", "", "colours dark light";
    Font in Font: later("Your own font"), "", "", "typeface custom";
    FontSmoothing in Font: later("Font smoothing"),
        later("How letter edges are smoothed. Changes take effect after restarting Yapfast."),
        later("Grayscale smooths letter edges with shades of gray. Subpixel uses the display's color channels for sharper edges. None turns smoothing off."),
        "antialiasing subpixel grayscale";
    ReadableText in Text: later("Readable text"),
        later("Messages, names, channels and what you type use Yapfast's own font in every theme."),
        later("The theme's art, colours and layout stay."), "";
    TextGlow in Text: later("Draw text glow"),
        later("The soft edge a theme puts round text."),
        later("Off, text keeps its shadow and outline and takes less drawing."), "";
    Submenus in Menus: later("Submenus"), later("Whether a row's submenu opens beside the menu or folds down inside it."), "", "";
    SubmenusSlide in Menus: later("Slide submenus open"), later("Off, a menu's lists open and fold at once."), "", "animation";
    DockPeople in Sidebar: later("Show who's in the call under Voice Connected"),
        later("Lists the first eight people in your call at the sidebar's foot."),
        later("So you can see them from anywhere in the app."), "voice users";
    BoostGoal in Sidebar: later("Show boost goal"),
        later("The server's boost progress bar over its channels."), "", "boosts progress";
    PlainFolderIcons in Sidebar: later("Use plain folder icons"),
        later("Replace server previews in closed folders with a single coloured icon."), "", "server list rail";
    MentionColours in Sidebar: later("Colour badges by mention type"),
        later("Turn off to show all mention counts in red."), "", "colors notifications server channel role";
    ActivityCards in Sidebar: later("Show activity cards"),
        later("What people in the server are playing, above its member list."),
        later("Off, only the Activity heading stays, and its eye shows them again."), "";
    ProfileEffects in People: later("Play profile effects"), later("The animations some people put over their profile cards."), "", "";
    Decorations in People: later("Show avatar decorations"), later("The pictures around people's avatars."), "", "";
    Nameplates in People: later("Show nameplates"),
        later("The pictures behind people's rows in the member list and on your account card."), "", "";
    MovingCosmetics in People: later("Animate decorations and nameplates"),
        later("They play when pointed at, as in Discord. Off, they hold still."), "", "";
    NameStyles in People: later("Show name styles"), later("The fonts and colours people give their display names."), "", "";
    NameColours in People: later("Draw role colour gradients"),
        later("The colours that run across a name with a gradient or holographic role colour."),
        later("Off, the name keeps the role's first colour."), "";
    ServerTags in People: later("Show server tags"), later("The tag and its badge beside people's names."), "", "clan";
    ProfileFrames in People: later("Show profile frames"), later("The frames some people put around their profile cards."), "", "";
    Badges in People: later("Show badges"),
        later("The badges Discord lists on a profile, and the levels its tooltips show."),
        later("Off, neither their pictures nor their levels are asked for."), "";
    ProfileBackgrounds in People: later("Show profile backgrounds"),
        later("The banner picture at the top of a profile card, and its colour."),
        later("Off, the top keeps the card's own colour and no banner is asked for."), "banner";
    CardConnections in People: later("Show connections on profile cards"),
        later("The accounts people link, such as Steam or GitHub, on the card as on the full profile."), "", "";

    // Themes: the applied theme's own settings, then every theme's.
    ThemeContent in ThemeApplied: later("Let the theme style people's profiles and media"),
        later("Off, everyone's pictures, colours and profiles show as they made them."), "", "avatars banners";
    ThemeNotificationSounds in ThemeApplied: later("Notification sounds"),
        later("The theme's sounds for messages, mentions and calls, in place of Yapfast's."),
        later("Your sound volumes and Do Not Disturb still apply."), "theme sound pack";
    ThemeInterfaceSounds in ThemeApplied: later("Interface sounds"),
        later("Clicks, hovers, menus and send. Only while Yapfast is in front, never in Do Not Disturb."), "",
        "theme ui click hover";
    ThemeInterfaceVolume in ThemeApplied: later("Interface sound volume"), later("How loud the theme's interface sounds play."), "", "";
    ThemePerformance in ThemeMotion: later("Performance"),
        later("How much of an installed theme runs: every animation, the light ones, or none."), "",
        "full balanced light fps battery cpu animations";
    ThemeReduceMotion in ThemeMotion: later("Reduce motion"),
        later("Stills themes' animations and effects, and GIFs, emoji and stickers. Accessibility has it too."),
        later("It holds whatever Performance is set to."), "reduced accessibility";
    ThemeTransitions in ThemeMotion: later("Transitions between channels"),
        later("A theme's fade or dissolve when you change channel or server, at Full."),
        later("Off, a channel shows at once."), "animation fade dissolve";

    // Window.
    AppIconFollowsTheme in AppIcon: later("Match the application icon to the theme"),
        later("Use the Yapfast icon for themes without a matching icon."), "", "theme automatic logo";
    AppIcon in AppIcon: later("Application icon"), "", "", "logo";
    TrayIcon in AppIcon: later("Use the application icon in the tray"), later("Off, the tray icon has its own choice."), "", "";
    SystemTitleBar in TitleBar: later("Use the system title bar"),
        later("Your desktop draws the window's title bar and buttons. Off, Yapfast draws its own."), "", "decorations";
    DiscordBar in TitleBar: later("Show Discord's bar"),
        later("Back and Forward, where you are, the Inbox and Help, as Discord's app shows them."),
        later("Off, the Inbox and Help go to the channel's header."), "";
    SeeThrough in SeeThrough: later("See-through window"),
        later("How much of your desktop shows through the window's background."),
        later("Text, menus and popouts stay solid."), "transparent blur frosted glass acrylic mica";
    CloseToTray in Startup: later("Close to tray"),
        later("Closing the window keeps Yapfast running in the system tray, with any call."),
        later("Quit from the tray icon's menu."), "minimize";
    OpenOnStartup in Startup: later("Automatically open Yapfast when your computer starts up"), "", "", "autostart login";
    StartMinimized in Startup: later("Start Yapfast minimized"), later("Start Yapfast in the background, out of your way."), "", "tray";
    MultipleWindows in Startup: later("Allow multiple windows"),
        later("Starting Yapfast while it runs opens another Yapfast, with its own window and tray icon."),
        later("Off, it brings the open window forward."), "instances";

    // Advanced.
    GpuRendering in Performance: later("Render with the GPU"),
        later("Hardware acceleration. Off, Yapfast draws on the processor, which uses about half the memory."),
        "", "graphics card";
    VoicePrime in Network: later("Send packets before joining a call"),
        later("Some networks that block calls let them through after a few small packets."),
        later("Before a call connects, sends a few small packets to the voice server, then waits, as Discord Drover does. Joining a call takes the wait longer."),
        "drover blocked censorship";
    Proxy in Network: later("Proxy"), later("For Discord's messages, pictures, captchas and the connections calls start with."),
        later("A call's sound and video don't go through it. Use only a proxy you trust. socks5h:// lets the proxy look up Discord's addresses, where your network's lookups are blocked."),
        "socks5 http blocked";
    DeveloperMode in Developer: later("Developer Mode"),
        later("Menus offer Copy ID for servers, channels and people."),
        later("Which helps when you write apps that use the Discord API."), "copy id";
    DiscordLinks in Developer: later("Open Discord links in Yapfast"),
        later("discord:// links from other apps and shortcuts open here instead of Discord."),
        later("Turning it off gives them back to the app that had them."), "protocol handler";
    LogLevel in Developer: later("Log level"), later("How much Yapfast writes to its log."), "", "diagnostics debug";

    // Discord.
    HiddenChannels in DiscordSync: later("Show channels you can't access"),
        later("They appear locked. Server admins hid them on purpose."), "", "";
    SyncReads in DiscordSync: later("Mark messages read on Discord"),
        later("Channels you read in Yapfast show as read in the Discord apps too."), "", "ack";
    ShowIdle in DiscordSync: later("Show me as idle when I'm away"),
        later("After 10 minutes without using Yapfast, as in Discord."),
        later("Either way, your phone gets notifications while you're away."), "afk status";
    HideBlocked in DiscordSync: later("Hide messages from people you blocked"),
        later("Leaves them out entirely, rather than showing a line you can open."), "", "";

    // Game Overlay.
    Overlay in Overlay: later("Show an overlay over games"),
        later("See who's talking, watch streams and answer messages without leaving your game."),
        later("It's a layer of your desktop over the game and never touches the game itself. A game in exclusive full screen covers it: play in a borderless window."),
        "hud widget in game";
    OverlayShortcut in Overlay: later("Open it with"), "", "", "keybind hotkey shortcut";
    OverlayGamesOnly in Overlay: later("Only open over a game"),
        later("The shortcut does nothing unless a game is in front."),
        later("That's any game listed below with its switch on. Playing a new one adds it. Turn this off to arrange the overlay without a game."),
        "desktop focus window";
    OverlayOpacity in OverlayDisplay: later("Background opacity"),
        later("How solid pinned widgets are while you play."), "", "transparency";
    OverlayVoiceScale in OverlayDisplay: later("Voice list size"),
        later("Scale the avatars and names in the call overlay."), "", "scale compact small large";
    OverlaySpeaking in OverlayDisplay: later("Only show people speaking"),
        later("Opening the overlay still shows everyone in the call."), "", "voice list names";
    OverlayMessages in OverlayDisplay: later("Show new messages"),
        later("What your desktop would notify you of shows over the game instead, for a few seconds."), "", "notifications popups toasts";

    // Game Activity.
    ShareGame in Games: later("Share the game you play"),
        later("Your Discord account keeps this setting, so it's the same in Discord's apps."),
        later("Yapfast looks for games among the programs running, and on Linux takes the Rich Presence games send."),
        "rich presence status playing";
    ActivityHistory in Games: later("Save activity to Discord"),
        later("Send shared games and Spotify tracks and episodes to Discord for Recent Activity."),
        later("Applies to this account on this device. Turning it off stops new reports and leaves past activity on Discord."),
        "privacy statistics history music";

    // About.
    CheckUpdates in Updates: later("Check for updates"), later("Checks for new versions every 6 hours."), "", "upgrade";
    Nightlies in Updates: later("Include nightly builds"), later("Get the newest features before release. Expect some bugs."), "", "beta prerelease";
}

impl Key {
    pub fn entry(self) -> &'static Entry {
        &CATALOG[self as usize]
    }

    pub fn card(self) -> Card {
        self.entry().card
    }

    pub fn section(self) -> Section {
        self.card().section()
    }

    /// The key a NEW tag knows it by (`yapfast_core::new_tags`).
    pub fn tag(self) -> Option<&'static str> {
        match self {
            Key::CheckUpdates => Some("check-updates"),
            Key::Nightlies => Some("update-nightlies"),
            _ => None,
        }
    }
}

/// The settings on `card`, in their order.
pub fn keys(card: Card) -> impl Iterator<Item = Key> {
    CATALOG
        .iter()
        .filter(move |entry| entry.card == card)
        .map(|entry| entry.key)
}

/// Whether a search for `query` finds something described by `texts`:
/// every word of it is in one of them, whatever the case. No words find
/// nothing.
pub fn matches(query: &str, texts: &[&str]) -> bool {
    let query = query.to_lowercase();
    let mut words = query.split_whitespace().peekable();
    words.peek().is_some()
        && words.all(|word| texts.iter().any(|text| text.to_lowercase().contains(word)))
}

/// The settings a search for `query` finds: every word of it is in the
/// setting's name, what it does, its card or page, or its search words.
pub fn found(query: &str) -> impl Iterator<Item = &'static Entry> {
    let query = query.to_owned();
    CATALOG.iter().filter(move |entry| {
        matches(
            &query,
            &[
                entry.label,
                entry.hint,
                entry.more,
                entry.words,
                entry.card.title(),
                entry.card.section().title(),
                tr(entry.label),
                tr(entry.hint),
                tr(entry.more),
                tr(entry.card.title()),
            ],
        )
    })
}

/// What a search led to, which its page shows found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    Setting(Key),
    /// One of Keybinds' default shortcuts: its group (`None`, the list's
    /// own shortcut over the groups) and its place in it.
    Shortcut(Option<usize>, usize),
}

impl Found {
    /// The page it's on.
    pub fn section(self) -> Section {
        match self {
            Found::Setting(key) => key.section(),
            Found::Shortcut(..) => Section::Keybinds,
        }
    }
}

/// Something a page has that isn't a setting with a row in the table: an
/// editor, a list, a button. A search finds it and opens its page, on
/// its tab where the page has tabs.
pub struct Place {
    pub section: Section,
    pub label: &'static str,
    pub hint: &'static str,
    pub words: &'static str,
    /// Only there with a Discord account linked, outside the preview.
    pub linked: bool,
    /// The tab of Themes it's on.
    pub tab: Option<Tab>,
}

const fn place(
    section: Section,
    label: &'static str,
    hint: &'static str,
    words: &'static str,
) -> Place {
    Place {
        section,
        label,
        hint,
        words,
        linked: false,
        tab: None,
    }
}

const fn linked(place: Place) -> Place {
    Place {
        linked: true,
        ..place
    }
}

const fn on_tab(place: Place, tab: Tab) -> Place {
    Place {
        tab: Some(tab),
        ..place
    }
}

/// The places, in their pages' order.
pub const PLACES: &[Place] = &[
    linked(place(
        Section::Account,
        later("Username"),
        later("Change your Discord username."),
        "name handle rename",
    )),
    linked(place(
        Section::Account,
        later("Custom status"),
        later("The line and emoji under your name."),
        "emoji away message",
    )),
    place(
        Section::Account,
        later("Sign out"),
        later("Leave this account on this device."),
        "log out logout switch account",
    ),
    place(
        Section::Profiles,
        later("Main profile"),
        later("Your display name, pronouns, avatar, banner and bio."),
        "about me nickname picture colour edit",
    ),
    place(
        Section::Profiles,
        later("Per-server profiles"),
        later("A name, avatar, banner and bio for one server."),
        "nickname guild edit",
    ),
    place(
        Section::ConnectedApps,
        later("Connections"),
        later("Accounts linked to your Discord account, such as Steam, Spotify or GitHub."),
        "link twitch youtube xbox playstation reddit",
    ),
    place(
        Section::ConnectedApps,
        later("Authorized apps"),
        later("Apps and bots allowed to use your Discord account."),
        "oauth bot deauthorize permissions",
    ),
    place(
        Section::Keybinds,
        later("Custom keybinds"),
        later("Mute, deafen or talk from any app."),
        "global hotkey shortcut push to talk push to mute toggle mute toggle deafen vad",
    ),
    on_tab(
        place(
            Section::Themes,
            later("Installed themes"),
            later("Apply, update or remove the themes you have."),
            "uninstall delete",
        ),
        Tab::Installed,
    ),
    on_tab(
        place(
            Section::Themes,
            later("Theme marketplace"),
            later("Browse themes people made and install one."),
            "download get more store",
        ),
        Tab::Marketplace,
    ),
    on_tab(
        place(
            Section::Themes,
            later("Add a theme from a URL"),
            later("Install a theme from its GitHub repository."),
            "link import",
        ),
        Tab::AddFromUrl,
    ),
    on_tab(
        place(
            Section::Themes,
            later("Create a theme"),
            later("Make a theme of your own from a colour or a picture."),
            "custom new editor make",
        ),
        Tab::Create,
    ),
];

/// The places a search for `query` finds, each with its place in
/// [`PLACES`].
pub fn places(query: &str) -> impl Iterator<Item = (usize, &'static Place)> {
    let query = query.to_owned();
    PLACES.iter().enumerate().filter(move |(_, place)| {
        matches(
            &query,
            &[
                place.label,
                place.hint,
                place.words,
                place.section.title(),
                tr(place.label),
                tr(place.hint),
            ],
        )
    })
}

/// What puts `key` back to its default, when it has one and isn't at it:
/// the events its own control would send. A device, a key, a file or a
/// choice with no default of its own has none.
pub fn restore(key: Key, layout: &Layout, state: &AppState) -> Vec<Event> {
    let prefs = &layout.prefs;
    let voice = &layout.voice;
    let modules = voice.voice_modules;
    let on = |value: Option<bool>| value.unwrap_or(true);
    let pref = |pref: Pref| vec![Event::Pref(pref)];
    let call = |event: Voice| vec![Event::Voice(event)];
    let look = |event: Look| vec![Event::Theme(event)];
    // A switch that's on unless turned off, and one that's off unless on.
    let back_on = |value: Option<bool>, make: fn(bool) -> Pref| {
        if on(value) {
            Vec::new()
        } else {
            pref(make(true))
        }
    };
    let back_off = |value: bool, make: fn(bool) -> Pref| {
        if value { pref(make(false)) } else { Vec::new() }
    };
    let cosmetics = prefs.cosmetics();
    let stock = yapfast_core::application::Cosmetics::default();
    let cosmetic = |now: bool, stock: bool, which: Cosmetic| {
        if now == stock {
            Vec::new()
        } else {
            look(Look::Profile(which, stock))
        }
    };
    let animated = |kind: AnimationKind| {
        if kind.enabled(prefs) {
            Vec::new()
        } else {
            pref(Pref::AnimateKind(kind, true))
        }
    };
    match key {
        Key::MicrophoneVolume if voice.microphone_volume.unwrap_or(100) != 100 => {
            call(Voice::Volume(true, 100, true))
        }
        Key::SpeakerVolume if voice.speaker_volume.unwrap_or(100) != 100 => {
            call(Voice::Volume(false, 100, true))
        }
        Key::InputMode if voice.input_mode != InputMode::VoiceActivity => {
            call(Voice::InputMode(false))
        }
        Key::InputSensitivity
            if voice
                .input_sensitivity
                .is_some_and(|at| at != DEFAULT_SENSITIVITY as i32) =>
        {
            call(Voice::Sensitivity(
                (DEFAULT_SENSITIVITY as i32 + 80) as u32,
                true,
            ))
        }
        Key::PushToTalkDelay
            if voice
                .push_to_talk_release_delay
                .is_some_and(|delay| delay != DEFAULT_RELEASE_DELAY) =>
        {
            call(Voice::TalkDelay(DEFAULT_RELEASE_DELAY, true))
        }
        Key::UnmuteOnJoin if !on(layout.unmute_on_join) => call(Voice::UnmuteOnJoin(true)),
        Key::NoiseSuppression
            if voice.noise_suppression.effective() != Suppressor::default().effective() =>
        {
            call(Voice::Noise(0))
        }
        Key::NoiseStrength if voice.noise_strength != Strength::default() => {
            call(Voice::Strength(1))
        }
        Key::LevelVoice if !on(voice.level_voice) => call(Voice::LevelVoice(true)),
        Key::RoomEcho if voice.reduce_room_echo => call(Voice::Dereverb(false)),
        Key::GpuEncoding => back_on(voice.gpu_encoding, Pref::GpuEncoding),
        Key::GpuDecoding => back_on(voice.gpu_decoding, Pref::GpuDecoding),
        Key::LivePreview => back_off(voice.enhanced_live_preview, Pref::EnhancedLivePreview),
        Key::HideShareCursor => back_off(voice.hide_share_cursor, Pref::HideShareCursor),
        Key::RawMicrophone if modules.raw => call(Voice::RawMicrophone(false)),
        Key::StereoMicrophone if modules.stereo => call(Voice::StereoMicrophone(false)),
        Key::Bitrate if modules.bitrate_kbps != DEFAULT_KBPS => {
            call(Voice::Bitrate(DEFAULT_KBPS - LEAST_KBPS, true))
        }
        Key::ConstantBitrate if modules.constant_bitrate => call(Voice::ConstantBitrate(false)),
        Key::MicrophoneBoost if modules.boost_db != 0.0 => call(Voice::Boost(0, true)),
        Key::PacketPriority if voice.discord_voice_qos => call(Voice::DiscordVoiceQos(false)),
        Key::WindowsEffects if voice.windows_microphone_effects => {
            call(Voice::WindowsEffects(false))
        }
        Key::SoundVolume if voice.sound_volume.unwrap_or(100) != 100 => {
            pref(Pref::SoundVolume(100, true))
        }
        Key::CurrentChannelSound => {
            back_off(prefs.sound_in_current_channel, Pref::SoundInCurrentChannel)
        }
        Key::AdjustEachSound => back_off(voice.adjust_each_sound, Pref::AdjustEach),
        Key::LinkPreviews => back_on(prefs.link_previews, Pref::LinkPreviews),
        Key::CompactAvatars => back_off(prefs.display_compact_avatars, Pref::CompactAvatars),
        Key::CollapseLong => back_off(layout.collapse_long, Pref::CollapseLong),
        Key::BoostGems => back_on(prefs.boost_gems, Pref::BoostGems),
        Key::ShareTyping => back_on(prefs.share_typing, Pref::ShareTyping),
        Key::ReplyPing => back_on(prefs.reply_ping, Pref::ReplyPing),
        Key::StripTracking => back_on(prefs.strip_tracking, Pref::StripTracking),
        Key::SplitLongMessages => back_off(prefs.split_long_messages, Pref::SplitLongMessages),
        Key::PeekChannels => back_off(layout.peek_channels, Pref::PeekChannels),
        Key::ReactionDigits => back_off(layout.reaction_digits, Pref::ReactionDigits),
        Key::DmSearchSwitcher => back_off(layout.dm_search_switcher, Pref::DmSearchSwitcher),
        Key::Notifications => back_on(prefs.notifications, Pref::Notifications),
        Key::NotificationText => back_on(prefs.notification_text, Pref::NotificationText),
        Key::FlashTaskbar => back_on(prefs.flash_taskbar, Pref::FlashTaskbar),
        Key::TimeFormat if prefs.twelve_hour_clock.is_some() => pref(Pref::TimeFormat(None)),
        Key::ClockSeconds => back_off(prefs.clock_seconds, Pref::Seconds),
        Key::TextSize if prefs.text_px() != DEFAULT_TEXT_SIZE => vec![
            Event::Pref(Pref::TextPx(DEFAULT_TEXT_SIZE)),
            Event::Pref(Pref::KeepTextPx),
        ],
        Key::ScrollSpeed if prefs.scroll_speed() != 100 => SCROLL_SPEEDS
            .iter()
            .position(|&speed| speed == 100)
            .map(|index| Event::Pref(Pref::ScrollSpeed(index)))
            .into_iter()
            .collect(),
        // Default sets the spacing back to the display's own, as Discord's
        // client does.
        Key::ChatDisplay => back_off(prefs.message_display_compact, Pref::CompactDisplay),
        Key::GroupSpacing if prefs.group_spacing().is_some() => pref(Pref::GroupSpacing(None)),
        Key::ReducedMotion => back_off(layout.reduce_motion, Pref::ReducedMotion),
        Key::SyncReducedMotion => back_off(layout.sync_reduced_motion, Pref::SyncReducedMotion),
        Key::SmoothScroll if layout.smooth_scroll.is_some() => pref(Pref::SmoothScroll(None)),
        Key::KineticScroll => back_off(layout.kinetic_scroll, Pref::KineticScroll),
        Key::Animations if prefs.animate != Animate::default() => pref(Pref::Animate(0)),
        Key::AnimateGifs => animated(AnimationKind::Gif),
        Key::AnimateStickers => animated(AnimationKind::Sticker),
        Key::AnimateEmoji => animated(AnimationKind::Emoji),
        Key::AnimateOther => animated(AnimationKind::Other),
        Key::ReadableText if layout.readable_text => look(Look::ReadableText(false)),
        Key::TextGlow if !on(prefs.text_glow) => look(Look::TextGlow(true)),
        Key::Submenus if crate::menus::folds(layout) => pref(Pref::SubmenusBeside(true)),
        Key::SubmenusSlide => back_on(layout.submenus_slide, Pref::SubmenusSlide),
        Key::DockPeople if layout.dock_people => call(Voice::DockPeople(false)),
        Key::BoostGoal => back_on(prefs.boost_goal, Pref::BoostGoal),
        Key::PlainFolderIcons => back_off(prefs.plain_folder_icons, Pref::PlainFolderIcons),
        Key::MentionColours => back_on(prefs.mention_colours, Pref::MentionColours),
        Key::ActivityCards if state.activity_cards_hidden => {
            look(Look::Profile(Cosmetic::MemberActivity, true))
        }
        Key::ProfileEffects => cosmetic(cosmetics.effects, stock.effects, Cosmetic::Effects),
        Key::Decorations => cosmetic(
            cosmetics.decorations,
            stock.decorations,
            Cosmetic::Decorations,
        ),
        Key::Nameplates => cosmetic(on(prefs.nameplates), true, Cosmetic::Nameplates),
        Key::MovingCosmetics => cosmetic(cosmetics.moving, stock.moving, Cosmetic::Moving),
        Key::NameStyles => cosmetic(
            cosmetics.name_styles,
            stock.name_styles,
            Cosmetic::NameStyles,
        ),
        Key::NameColours => cosmetic(
            cosmetics.name_colours,
            stock.name_colours,
            Cosmetic::NameColours,
        ),
        Key::ServerTags => cosmetic(
            cosmetics.server_tags,
            stock.server_tags,
            Cosmetic::ServerTags,
        ),
        Key::ProfileFrames => cosmetic(cosmetics.frames, stock.frames, Cosmetic::Frames),
        Key::Badges => cosmetic(cosmetics.badges, stock.badges, Cosmetic::Badges),
        Key::ProfileBackgrounds => {
            cosmetic(cosmetics.background, stock.background, Cosmetic::Background)
        }
        Key::CardConnections if prefs.card_connections => look(Look::CardConnections(false)),
        // The applied theme's own settings are kept per theme: no one
        // default to go back to.
        Key::ThemePerformance if layout.theme_performance != Performance::default() => {
            look(Look::Performance(Performance::default().index()))
        }
        Key::ThemeReduceMotion => back_off(layout.reduce_motion, Pref::ReducedMotion),
        Key::ThemeTransitions if layout.theme_transitions => look(Look::ThemeTransitions(false)),
        Key::AppIconFollowsTheme if !prefs.application_icon_follows_theme() => {
            vec![Event::DesktopIcon(DesktopIcon::FollowTheme(true))]
        }
        Key::DiscordBar => back_on(layout.discord_bar, Pref::DiscordBar),
        Key::Overlay => back_off(layout.overlay.on, Pref::Overlay),
        Key::OverlayOpacity if layout.overlay.opacity != crate::overlay::OPACITY => {
            pref(Pref::OverlayOpacity(crate::overlay::OPACITY, true))
        }
        Key::OverlayGamesOnly if !layout.overlay.games_only => pref(Pref::OverlayGamesOnly(true)),
        Key::OverlaySpeaking => back_off(layout.overlay.speaking_only, Pref::OverlaySpeaking),
        Key::OverlayMessages if !layout.overlay.messages => pref(Pref::OverlayMessages(true)),
        Key::CloseToTray => back_on(prefs.close_to_tray, Pref::CloseToTray),
        Key::MultipleWindows => back_off(prefs.multiple_windows, Pref::MultipleWindows),
        Key::DeveloperMode => back_off(layout.developer_mode, Pref::DeveloperMode),
        Key::HiddenChannels => back_off(prefs.show_hidden_channels, Pref::ShowHiddenChannels),
        Key::SyncReads => back_on(prefs.sync_discord_reads, Pref::SyncReads),
        Key::ActivityHistory => state
            .discord_user
            .as_ref()
            .filter(|user| prefs.discord_activity_history.contains(*user))
            .map(|user| {
                vec![Event::Game(super::pages::GameEvent::History(
                    user.clone(),
                    false,
                ))]
            })
            .unwrap_or_default(),
        Key::ShowIdle => back_on(prefs.show_idle, Pref::ShowIdle),
        Key::HideBlocked => back_off(layout.hide_blocked, Pref::HideBlocked),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_is_at_its_own_place_in_the_table() {
        for (place, entry) in CATALOG.iter().enumerate() {
            assert_eq!(entry.key as usize, place, "{:?}", entry.key);
            assert!(!entry.label.is_empty(), "{:?}", entry.key);
        }
    }

    /// Every key the core tags has a setting that carries its tag.
    #[test]
    fn every_tagged_setting_has_its_tag() {
        for tag in &yapfast_core::new_tags::NEW {
            assert!(
                CATALOG.iter().any(|entry| entry.key.tag() == Some(tag.key)),
                "{}",
                tag.key
            );
        }
    }

    #[test]
    fn a_search_finds_settings_by_their_words_card_and_page() {
        let labels = |query: &str| -> Vec<&str> { found(query).map(|entry| entry.label).collect() };
        assert_eq!(labels("room echo"), ["Take out your room's echo"]);
        assert!(labels("ptt").contains(&"Push to talk keybind"));
        assert!(labels("noise").contains(&"Noise suppression strength"));
        // A card's title finds its settings, and so does a page's.
        assert!(labels("soundboard").contains(&"Entrance sound"));
        assert!(labels("accessibility").contains(&"Scroll speed"));
        assert!(labels("  ").is_empty());
        assert!(labels("no such setting").is_empty());
    }

    #[test]
    fn a_hint_fits_on_a_line_or_two() {
        for entry in CATALOG {
            assert!(
                entry.hint.len() <= 100,
                "{:?}'s hint is {} long; put the rest behind its info button",
                entry.key,
                entry.hint.len()
            );
        }
    }

    #[test]
    fn resetting_icon_matching_restores_the_switch() {
        let mut layout = Layout::default();
        layout.prefs.application_icon_follows_theme = Some(false);
        assert!(matches!(
            restore(Key::AppIconFollowsTheme, &layout, &AppState::default()).as_slice(),
            [Event::DesktopIcon(DesktopIcon::FollowTheme(true))]
        ));
    }

    #[test]
    fn history_reset_only_applies_to_the_account_that_opted_in() {
        let mut layout = Layout::default();
        let mut state = AppState::default();
        state.discord_user = Some("7".into());
        assert!(restore(Key::ActivityHistory, &layout, &state).is_empty());
        std::sync::Arc::make_mut(&mut layout.prefs.discord_activity_history).insert("7".into());
        assert!(matches!(
            restore(Key::ActivityHistory, &layout, &state).as_slice(),
            [Event::Game(super::super::pages::GameEvent::History(user, false))] if user == "7"
        ));
        state.discord_user = Some("8".into());
        assert!(restore(Key::ActivityHistory, &layout, &state).is_empty());
    }

    #[test]
    fn a_setting_at_its_default_has_nothing_to_put_back() {
        let layout = Layout::default();
        let state = AppState::default();
        for entry in CATALOG {
            assert!(
                restore(entry.key, &layout, &state).is_empty(),
                "{:?}",
                entry.key
            );
        }
    }
}
