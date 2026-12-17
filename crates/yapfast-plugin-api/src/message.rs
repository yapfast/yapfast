//! What crosses the pipe between Yapfast and the plugin helper.
//!
//! These are the payloads of the [`crate::frame`] kinds: the parent asks the
//! helper to run something, the helper reports back, and a guest's host calls
//! travel the other way to be answered by the parent, which holds the token, the
//! network gate and the consent dialogs.
//!
//! A frame's `id` pairs a request with its answer for either direction, so the
//! enums here carry no ids of their own.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::call::{CommandInvocation, CommandOutcome, HostCall, HostReturn};
use crate::code::CodeBlockRequest;
use crate::event::{EventEnvelope, TopicEvent};
use crate::hook::{HookOutcome, HookRequest};
use crate::identity::{Identity, IdentityRequest};
use crate::ids::PluginId;

/// Where a plugin stands, as the page shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginStatus {
    /// Files on disk; nothing in memory.
    Installed,
    /// A registry entry in the parent; the helper needn't be running.
    Enabled,
    /// An instance in the helper.
    Active,
    /// It trapped, ran out of memory or missed a deadline, and will be
    /// re-instantiated on its next trigger.
    Faulted { reason: String, memory_pages: u32 },
    /// Three strikes in a minute: it stays off until the person enables it.
    Suspended { reason: String },
}

/// Why an instance was discarded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// WebAssembly trapped.
    Trap,
    /// It went past its page limit, which traps as `oom`; the instance can't
    /// shrink, so it's discarded.
    OutOfMemory,
    /// It ran past its deadline and was cancelled.
    Deadline,
    /// The module didn't instantiate.
    BadModule,
    /// `yf_activate` failed or ran late.
    ActivateFailed,
    /// Its answers weren't the shape the ABI says.
    BadAnswer,
}

/// What went wrong, in words a person can read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fault {
    pub kind: FaultKind,
    pub reason: String,
}

/// One line of a plugin's log, ring-buffered in its registry entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogRecord {
    pub level: LogLevel,
    pub target: String,
    pub message: String,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
}

/// The levels a guest's log lines are kept at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

/// What to load before activating a plugin: the fields [`ToHelper::Load`]
/// carries, for the one request that both loads and activates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Activation {
    pub wasm: PathBuf,
    pub memory_pages: u32,
    pub wasi: bool,
    /// What the plugin's last `yf_deactivate` handed on, when it is being
    /// replaced rather than loaded for the first time: the state crosses the
    /// swap, so an update doesn't cost the plugin's memory of where it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Whether the plugin sits in a hook chain (`message.pre_send` and the
    /// rest): its instance is then kept rather than evicted as idle, because a
    /// hook answers inside tens of milliseconds and a fresh instance, its
    /// `yf_activate` and its reads of its settings would spend them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hooks: bool,
}

/// The parent's request to the helper.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToHelper {
    /// The first frame: which API this parent speaks.
    Hello { api: u32 },
    /// What the person allows the helper: its whole memory budget and how long
    /// an instance may sit without a call before it is evicted, as
    /// [`crate::limits::Limits`] names them.
    ///
    /// It is sent once after [`FromHelper::Ready`] and again whenever the
    /// person changes either number, with frame id `0` and no answer: the
    /// helper applies what it is given and says nothing. Both fields are meant
    /// to be [`crate::limits::MEMORY_BUDGETS`] and [`crate::limits::IDLE_MINUTES`]
    /// steps, and one that isn't is snapped to the nearest step rather than
    /// refused.
    Limits { memory_mib: u32, idle_minutes: u32 },
    /// Load a module and its limits, without activating it.
    Load {
        plugin: PluginId,
        wasm: PathBuf,
        memory_pages: u32,
        wasi: bool,
    },
    /// Drop an instance, keeping nothing.
    Unload { plugin: PluginId },
    /// A plugin's settings, and its storage when the helper answers its reads:
    /// sent before a module is handed over and again on each change of a
    /// setting, so `settings.get`, `storage.get` and `storage.list` are
    /// answered in the helper at once instead of after a round trip.
    Kept {
        plugin: PluginId,
        settings: serde_json::Map<String, serde_json::Value>,
        /// None when the plugin may not keep anything, or keeps more than
        /// one frame carries.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        storage: Option<std::collections::BTreeMap<String, serde_json::Value>>,
    },
    /// Load this plugin's module if the helper hasn't been given it, then call
    /// `yf_activate`: one request for the whole phase.
    ///
    /// It is one request and not a `Load` followed by an `Activate` because the
    /// two are one phase. Between them the helper holds a module with no
    /// instance, which looks exactly like an idle plugin, and on a busy machine
    /// it left in that gap — the activation that arrived a moment later found a
    /// closed pipe, and the parent waited out its deadline. `load` is `None` for
    /// a module the helper already has.
    Activate {
        plugin: PluginId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        load: Option<Activation>,
    },
    /// Call `yf_deactivate`, which may hand state to the next activation.
    Deactivate { plugin: PluginId },
    /// Run an instance again with nothing new: an eviction clock's trigger.
    Kick {
        plugin: PluginId,
        /// The timer that fired, by the tag the plugin gave it, which the
        /// batch names under `timers`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timer: Option<String>,
    },
    /// A batch of events, already filtered and serialized.
    Event {
        plugin: PluginId,
        events: Vec<EventEnvelope>,
        /// What other plugins published to this one's topics, in the same call:
        /// a subscriber handles both in one `yf_event`.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        topics: Vec<TopicEvent>,
    },
    /// One hook, for the whole chain at once: the helper runs it as a single
    /// exchange, in this order, rather than one round trip per plugin.
    Hook {
        chain: Vec<PluginId>,
        /// Message interceptors the user has allowed to stop the chain.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        blockers: Vec<PluginId>,
        request: HookRequest,
    },
    /// A command the person typed, with its options.
    Command {
        plugin: PluginId,
        command: CommandInvocation,
    },
    /// One export of one plugin, called on behalf of another: `plugin.call`.
    ///
    /// It is a request of its own rather than a guest's call answered by the
    /// parent, because running it is the helper's to do: the callee's instance
    /// lives here, and the answer has to be its export's.
    Invoke {
        plugin: PluginId,
        /// The export on the callee's module, which the helper calls with the
        /// bytes and reads the answer from.
        function: String,
        /// What it is given, base64. A call carries bytes, not JSON, so a
        /// plugin can pass whatever its own pair of plugins agreed on.
        args_base64: String,
    },
    /// Ask a plugin to draw under a message it is on screen for, with
    /// `yf_decorate`: the answer is a widget tree, or nothing.
    ///
    /// It is a request rather than a guest call because the parent doesn't ask
    /// the guest anything: the plugin's instance lives here, and the drawing is
    /// its export's answer.
    Decorate {
        plugin: PluginId,
        request: DecorateRequest,
    },
    /// Ask a plugin how one person should look, with `yf_identity`: the answer
    /// is one [`Identity`], or nothing.
    ///
    /// It is one request per (person, server) and not per message: the parent
    /// keeps the answer, and every surface that shows that person reads it from
    /// there.
    Identity {
        plugin: PluginId,
        request: IdentityRequest,
    },
    /// Ask a plugin to colour one code block on screen, with `yf_code_block`:
    /// the answer is spans that spell the block again.
    CodeBlock {
        plugin: PluginId,
        request: CodeBlockRequest,
    },
    DecorateMember {
        plugin: PluginId,
        request: DecorateMemberRequest,
    },
    /// Something the person did with what this plugin drew, for its
    /// `yf_input`: a menu row it added, a widget it drew in a slot, a notice of
    /// its that was closed.
    ///
    /// There is no answer. A plugin that wants the person to see something says
    /// it the way it always does, with `ui.notice` or by drawing again, and a
    /// click that answered into thin air would be an answer nobody reads. It is
    /// still a request and not a call because the instance is the helper's: the
    /// parent turns the person's click into this, and the helper runs the
    /// export.
    Input { plugin: PluginId, input: InputEvent },
    /// The answer to a guest's host call.
    Return {
        plugin: PluginId,
        call: u64,
        answer: HostReturn,
    },
    /// Evict now: the idle clock ran out or the memory budget is full.
    Evict { plugin: PluginId },
    /// The parent is going away; exit.
    Shutdown,
}

/// What the person did with something a plugin drew, as `yf_input` is given it.
///
/// The names and values are the interface's own: `slot` is a slot's id, `id` is
/// a widget's, `target` is what a menu row was clicked on, and `subject` is what
/// a widget was drawn on. A plugin compares them with what it declared.
///
/// ```json
/// { "kind": "menu", "action": "wave", "target": "com.example.someone" }
/// { "kind": "widget", "slot": "composer", "id": "shout", "value": "", "subject": "1234" }
/// { "kind": "dismissed", "slot": "toast" }
/// { "kind": "clicked", "from": "notification", "id": "reminder-4" }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum InputEvent {
    /// A menu row the plugin added was chosen.
    Menu {
        /// The row's `action`, as the manifest declares it.
        action: String,
        /// What the menu was about, by the id every surface sends of it
        /// (`docs/plugins/abi.md`, "Ids"): a person's, a conversation's, a
        /// server's, a message's, an emoji's `name:id`.
        target: String,
        /// The conversation open when the row was chosen, so a plugin started
        /// by the click knows where the person is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        room: Option<String>,
        /// For an emoji's menu: the emoji the target names, with its picture.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emoji: Option<crate::shapes::EmojiView>,
    },
    /// A widget the plugin drew was clicked or changed.
    Widget {
        /// The slot it was drawn in.
        slot: String,
        /// The widget's own id.
        id: String,
        /// Its value after the change: a toggle's `true` or `false`, a select's
        /// option, an input's text, a slider's number, a link's own value, and
        /// nothing for a button.
        value: String,
        /// What it was drawn on: the message, or the open conversation.
        subject: String,
    },
    /// A notice or toast the plugin drew was closed, so it is leaving the
    /// screen.
    Dismissed {
        /// The slot it was in.
        slot: String,
    },
    /// The person pressed the keys they bound to one of the plugin's keybind
    /// actions. Which keys is theirs and is never said.
    Keybind {
        /// The action, as the manifest's `keybinds` names it.
        action: String,
    },
    /// The plugin's overlay is due its next frame, at the pace it asked for:
    /// the time, where the pointer is over the window, and the window's size,
    /// in the window's logical pixels.
    OverlayFrame {
        at_ms: u64,
        /// None while the pointer is outside the window.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pointer: Option<(i32, i32)>,
        width: u32,
        height: u32,
    },
    /// A sprite of its overlay that it made `clickable` was clicked.
    OverlayClick { id: String },
    /// The person clicked the plugin's own toast or OS notification that
    /// named a `room` or an `id`: `from` is `toast` or `notification`, and
    /// `id` is the one it was given (empty when it named only a room). The
    /// click is the person's gesture for the plugin.
    Clicked { from: String, id: String },
    /// The person clicked a channel or DM row of the sidebar in one of the
    /// ways the manifest's `row_clicks` takes: Yapfast didn't open the room,
    /// and the plugin does what it means. `click` is `ctrl`, `shift`, `alt`,
    /// `ctrl+shift` or `middle`. It is the person's gesture.
    RowClick { room: String, click: String },
    /// The person dragged a channel, thread or DM row of the sidebar onto a
    /// drop zone the manifest's `row_drags` names, and let go: `zone` is
    /// `beside` (the conversation's right half). Yapfast did nothing else
    /// with it; it is the person's gesture, so the plugin may answer with
    /// `ui.open_beside`.
    RowDrop { room: String, zone: String },
    /// The person clicked a tab of the plugin's strip (`ui.set_tabs`), or
    /// a bookmark under it when `bookmark` is true. The window opened the
    /// tab's room already unless the strip said `opens_rooms: false`. It is
    /// the person's gesture.
    TabSelect {
        id: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        bookmark: bool,
    },
    /// The person closed a tab: its close button or a middle click. The
    /// strip keeps the tab until the plugin sets the strip again without it.
    /// A gesture.
    TabClose { id: String },
    /// The person dragged a tab to a new place: `to` is the index it was
    /// dropped at among the tabs, before the strip changes. A gesture.
    TabReorder { id: String, to: usize },
    /// The person clicked the strip's plus button. A gesture.
    TabAdd {},
    /// The person clicked an entry of the plugin's column (`ui.set_column`):
    /// `entry` is `server`, `folder` or `item`, `id` the entry's. A server's
    /// click opened it and a folder's toggled it already; an item's does
    /// nothing but this. A gesture.
    ColumnClick { entry: String, id: String },
}

/// What `yf_decorate` may answer: what to draw under a message, a line beside
/// it, styles over words it already says, and whether the message or its media
/// should be hidden from view.
///
/// A bare widget tree is still an answer, so a plugin that draws and nothing else
/// says what it always said. The object form is for everything else:
///
/// ```json
/// { "hide_media": true }
/// { "hide": true, "tree": { "rows": [] } }
/// { "annotation": { "text": "hello (from French)", "tone": "muted" },
///   "marks": [{ "text": "bonjour", "style": "highlight" }] }
/// ```
///
/// Hiding is display only: nothing is deleted, nothing is sent, and turning the
/// plugin off brings the row back. Both flags need `messages.filter`.
///
/// What none of these can reach is the row's author, its time or Yapfast's
/// own badges: an annotation is a line of its own under the text, a mark only
/// styles words the message already says, and a card is drawn below the
/// message with the plugin's name on it.
/// The most characters a cover's words can have.
pub const BLUR_LABEL_CHARS: usize = 24;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decoration {
    /// The widget tree to draw under the row, when the plugin drew one.
    pub tree: Option<serde_json::Value>,
    /// Hide the whole row from view.
    pub hide: bool,
    /// Hide the row's pictures and files.
    pub hide_media: bool,
    /// Cover the row's pictures, blurred, until the person clicks one, as a
    /// spoiler is: what BlurNSFW does. Needs `messages.filter` too.
    pub blur_media: bool,
    /// What the cover says, in place of a spoiler's "SPOILER" ("NSFW",
    /// "Sensitive"): 24 characters at most, with `blur_media`.
    pub blur_label: String,
    /// With `hide`: leave a muted "blocked message" line in the row's place,
    /// with Show Message, as Discord does for a blocked person's message.
    pub collapse: bool,
    /// Hide the row's link previews and bots' embeds, for the person alone:
    /// `messages.filter` too.
    pub hide_embeds: bool,
    /// A line under the text, as the plugin wrote it: checked by the parent
    /// with [`Annotation::check`].
    pub annotation: Option<serde_json::Value>,
    /// Styles over words of the text, as the plugin wrote them: checked by the
    /// parent with [`Mark::check_all`].
    pub marks: Option<serde_json::Value>,
    /// Small badges on the author's line, after the name, as the plugin wrote
    /// them: checked by the parent with [`AuthorBadge::check_all`].
    pub author: Option<serde_json::Value>,
    /// Small pictures set into the text, as the plugin wrote them: checked by
    /// the parent with [`InlinePicture::check_all`].
    pub pictures: Option<serde_json::Value>,
    /// Lines over the message's links and mentions on hover: checked with
    /// [`LinkTip::check_all`].
    pub tooltips: Option<serde_json::Value>,
    /// Emoji hidden or shown as something else: checked with
    /// [`EmojiSwap::check_all`].
    pub emoji: Option<serde_json::Value>,
    /// Words of the text shown as other words, on this screen only: checked
    /// with [`TextReplace::check_all`]. Needs `messages.filter` too.
    pub replace: Option<serde_json::Value>,
    /// Pictures and words added to the message's reaction chips (who
    /// reacted): checked with [`ReactionChip::check_all`].
    pub reactions: Option<serde_json::Value>,
    /// Links of the message whose previews (a card, or a linked picture) are
    /// hidden for the person alone, as FakeNitro hides an emoji link's
    /// picture: checked with [`check_links`]. Needs `messages.filter` too.
    pub hide_links: Option<serde_json::Value>,
    /// Links of the message whose pictures show as its stickers, on their own
    /// at a sticker's size, rather than as linked pictures: checked with
    /// [`check_links`]. Needs `messages.filter` too.
    pub sticker_links: Option<serde_json::Value>,
}

impl Decoration {
    /// What a plugin's answer means, or `None` when it is not an answer at all.
    ///
    /// A bare object with `rows` is a tree, as it always was; `null`, or nothing,
    /// draws nothing and hides nothing.
    pub fn parse(answer: serde_json::Value) -> Option<Self> {
        if answer.is_null() {
            return None;
        }
        let object = answer.as_object()?;
        if object.contains_key("rows") {
            return Some(Decoration {
                tree: Some(answer),
                ..Decoration::default()
            });
        }
        let flag = |field: &str| object.get(field).and_then(serde_json::Value::as_bool);
        let present = |field: &str| object.get(field).filter(|value| !value.is_null()).cloned();
        let decoration = Decoration {
            tree: present("tree"),
            hide: flag("hide").unwrap_or(false),
            hide_media: flag("hide_media").unwrap_or(false),
            blur_media: flag("blur_media").unwrap_or(false),
            collapse: flag("collapse").unwrap_or(false),
            blur_label: object
                .get("blur_label")
                .and_then(serde_json::Value::as_str)
                .map(|words| {
                    words
                        .chars()
                        .filter(|character| !character.is_control())
                        .take(BLUR_LABEL_CHARS)
                        .collect::<String>()
                        .trim()
                        .to_owned()
                })
                .unwrap_or_default(),
            hide_embeds: flag("hide_embeds").unwrap_or(false),
            annotation: present("annotation"),
            marks: present("marks"),
            author: present("author"),
            pictures: present("pictures"),
            tooltips: present("tooltips"),
            emoji: present("emoji"),
            replace: present("replace"),
            reactions: present("reactions"),
            hide_links: present("hide_links"),
            sticker_links: present("sticker_links"),
        };
        if decoration.tree.is_none()
            && !decoration.hide
            && !decoration.hide_media
            && !decoration.blur_media
            && !decoration.hide_embeds
            && decoration.annotation.is_none()
            && decoration.marks.is_none()
            && decoration.author.is_none()
            && decoration.pictures.is_none()
            && decoration.tooltips.is_none()
            && decoration.emoji.is_none()
            && decoration.replace.is_none()
            && decoration.reactions.is_none()
            && decoration.hide_links.is_none()
            && decoration.sticker_links.is_none()
        {
            return None;
        }
        Some(decoration)
    }
}

/// A line a plugin adds under a message's text: a translation, a tag, a
/// summary. Drawn on its own line with the plugin's name before it, so it
/// never reads as part of what the author wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Annotation {
    pub text: String,
    /// `normal`, `muted`, `accent`, `success` or `warning`; never `danger`,
    /// which is Yapfast's own.
    #[serde(default)]
    pub tone: String,
    /// A colour of its own, `#rrggbb`, in place of the tone's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
}

impl Annotation {
    /// The longest annotation, in characters: a sentence or a short
    /// translation, not a second message.
    pub const MAX_CHARS: usize = 280;

    /// The tones an annotation may take.
    pub const TONES: [&str; 5] = ["normal", "muted", "accent", "success", "warning"];
    /// The tones of a status's dot, which a badge may wear besides those.
    pub const STATUS_TONES: [&str; 3] = ["status_online", "status_idle", "status_dnd"];

    /// A plugin's annotation, checked: one line of at most
    /// [`Self::MAX_CHARS`] characters, nothing that hides or turns text, and a
    /// tone from [`Self::TONES`].
    pub fn check(value: &serde_json::Value) -> Result<Self, String> {
        let mut annotation: Annotation = serde_json::from_value(value.clone())
            .map_err(|error| format!("its annotation: {error}"))?;
        let text = annotation.text.trim();
        if text.is_empty() {
            return Err("its annotation is empty".to_owned());
        }
        if text.chars().count() > Self::MAX_CHARS {
            return Err(format!(
                "its annotation is longer than {} characters",
                Self::MAX_CHARS
            ));
        }
        crate::text::check(text).map_err(|why| format!("its annotation: {why}"))?;
        crate::text::check_colour("its annotation's colour", annotation.colour.as_deref())?;
        annotation.text = text.to_owned();
        if annotation.tone.is_empty() {
            "muted".clone_into(&mut annotation.tone);
        }
        if !Self::TONES.contains(&annotation.tone.as_str()) {
            return Err(format!(
                "its annotation's tone `{}` isn't one of {}",
                annotation.tone,
                Self::TONES.join(", ")
            ));
        }
        Ok(annotation)
    }
}

/// A small badge a plugin puts on a message's author line, after the name:
/// what MoreUserTags and ShowBadgesInChat draw there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AuthorBadge {
    /// Left out when the badge is an icon or pictures alone.
    #[serde(default)]
    pub text: String,
    /// One of [`Annotation::TONES`]; `accent` when left out.
    #[serde(default)]
    pub tone: String,
    /// A word on hover, as a badge's description.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tooltip: String,
    /// A colour of its own, `#rrggbb`, in place of the tone's: the badge's
    /// ground and, unless `text_colour` says, its words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_colour: Option<String>,
    /// How it is drawn ([`BadgeLook`]): `solid`, `tint` or `plain`; left out,
    /// solid in a coloured tone or a colour of its own, plain in `normal` or
    /// `muted`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub look: String,
    /// One of Yapfast's icons by name (`ui::ICONS`) before its words; with
    /// no words, the icon alone, as a role's icon beside a name. An unknown
    /// name is left out.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// Pictures from the web after the words (ShowBadgesInChat's profile
    /// badges), each its own small picture with its own words on hover.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<BadgePicture>,
}

/// One picture on a badge: a Discord CDN address (drawn through Yapfast's own
/// picture store, as an avatar is), or an `https://` address on a host the
/// plugin's manifest lists with `images.web`. What Discord's profile badges
/// and a role's icon are drawn as.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BadgePicture {
    pub src: String,
    /// What it says on hover, as the badge's description (`Early Supporter`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tooltip: String,
}

impl BadgePicture {
    /// The most pictures one badge holds: a name has room for a few.
    pub const MAX: usize = 24;
    /// The longest hover line.
    pub const TOOLTIP_CHARS: usize = 120;

    /// A badge's pictures, checked: at most [`Self::MAX`], each an `https://`
    /// address and a line of words.
    pub fn check_all(pictures: &[Self]) -> Result<(), String> {
        if pictures.len() > Self::MAX {
            return Err(format!(
                "it put {} pictures on a badge, which takes {}",
                pictures.len(),
                Self::MAX
            ));
        }
        for picture in pictures {
            if !picture.src.starts_with("https://") || picture.src.len() > 2048 {
                return Err("a badge's picture is an https:// address".to_owned());
            }
            if picture.tooltip.chars().count() > Self::TOOLTIP_CHARS {
                return Err("a badge picture's words are too long".to_owned());
            }
            crate::text::check(&picture.tooltip)
                .map_err(|why| format!("a badge picture's words: {why}"))?;
        }
        Ok(())
    }
}

/// How a plugin's badge is drawn, each as one of Yapfast's own: `Solid` is
/// the APP tag's face (a ground in its colour, white bold words), `Tint` a
/// faint ground of its colour with its words in it, `Plain` its words alone in
/// its colour, as the time after a name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BadgeLook {
    #[default]
    Solid,
    Tint,
    Plain,
}

impl BadgeLook {
    /// The look a badge names, or the one its tone gives when it names none:
    /// plain in `normal` and `muted`, which are words rather than tags, solid
    /// otherwise. `None` for a name that isn't one.
    pub fn named(look: &str, tone: &str, coloured: bool) -> Option<Self> {
        Some(match look {
            "solid" => Self::Solid,
            "tint" => Self::Tint,
            "plain" => Self::Plain,
            "" if !coloured && matches!(tone, "" | "normal" | "muted") => Self::Plain,
            "" => Self::Solid,
            _ => return None,
        })
    }
}

impl AuthorBadge {
    /// The most a plugin puts on one author line.
    pub const MAX_BADGES: usize = 4;
    /// The longest badge, in characters: a tag, not a sentence.
    pub const MAX_CHARS: usize = 24;

    /// A plugin's badges, checked: at most [`Self::MAX_BADGES`], each one line
    /// of 1 to [`Self::MAX_CHARS`] characters in one of the annotation tones.
    pub fn check_all(value: &serde_json::Value) -> Result<Vec<Self>, String> {
        let mut badges: Vec<AuthorBadge> = serde_json::from_value(value.clone())
            .map_err(|error| format!("its author badges: {error}"))?;
        if badges.len() > Self::MAX_BADGES {
            return Err(format!(
                "it put {} badges on an author line, which takes {}",
                badges.len(),
                Self::MAX_BADGES
            ));
        }
        for badge in &mut badges {
            badge.text = badge.text.trim().to_owned();
            let count = badge.text.chars().count();
            // An icon alone is a badge too, its words its tooltip.
            if (count == 0 && badge.icon.is_empty() && badge.images.is_empty())
                || count > Self::MAX_CHARS
            {
                return Err(format!(
                    "an author badge is 1 to {} characters, an icon or pictures",
                    Self::MAX_CHARS
                ));
            }
            BadgePicture::check_all(&badge.images)?;
            if BadgeLook::named(&badge.look, "", false).is_none() {
                return Err(format!(
                    "an author badge's look `{}` isn't solid, tint or plain",
                    badge.look
                ));
            }
            crate::text::check(&badge.text).map_err(|why| format!("an author badge: {why}"))?;
            if badge.tooltip.chars().count() > Annotation::MAX_CHARS {
                return Err("an author badge's tooltip is too long".to_owned());
            }
            crate::text::check_colour("an author badge's colour", badge.colour.as_deref())?;
            crate::text::check_colour(
                "an author badge's text colour",
                badge.text_colour.as_deref(),
            )?;
            if badge.tone.is_empty() {
                "accent".clone_into(&mut badge.tone);
            }
            // A badge may be red too, or a status's colour, as a member badge may.
            if !Annotation::TONES.contains(&badge.tone.as_str())
                && badge.tone != "danger"
                && !Annotation::STATUS_TONES.contains(&badge.tone.as_str())
            {
                return Err(format!("an author badge's tone `{}` isn't one", badge.tone));
            }
        }
        Ok(badges)
    }
}

/// A style a plugin lays over words a message already says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkStyle {
    Bold,
    Italic,
    Strike,
    /// A tinted background behind the words, as a search's match shows.
    Highlight,
    /// Covered as a spoiler is until the person clicks it.
    Spoiler,
    /// A link to the mark's `url`, which asks before it leaves as a masked
    /// link does, since the words aren't the address.
    Link,
    /// Each letter bobs, a little after the one before it.
    Wiggle,
    /// The letters cycle through the colours of the rainbow.
    Rainbow,
    /// Only what `colour` and `background` say: the words in a colour, or on
    /// one.
    #[serde(alias = "color")]
    Colour,
}

impl MarkStyle {
    /// Whether the words move: drawn a frame at a time while on screen and
    /// still when pictures don't play.
    pub fn moves(self) -> bool {
        matches!(self, MarkStyle::Wiggle | MarkStyle::Rainbow)
    }
}

/// One style over every place the message's text says `text`.
///
/// A mark names words rather than offsets, so it means the same thing however
/// the message's markdown lays out, and it can't say anything the message
/// doesn't: words the text doesn't hold are simply not styled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub text: String,
    pub style: MarkStyle,
    /// Where a `link` mark goes: an `http` or `https` address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// A line shown while the pointer is over the words, any style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// The words' colour and a ground behind them, `#rrggbb`, with any style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
}

impl Mark {
    /// The most marks one plugin lays over one message.
    pub const MAX_MARKS: usize = 16;

    /// The longest run of words one mark names, in characters.
    pub const MAX_CHARS: usize = 200;

    /// A plugin's marks, checked: a list of at most [`Self::MAX_MARKS`], each
    /// naming 1 to [`Self::MAX_CHARS`] characters of one line.
    pub fn check_all(value: &serde_json::Value) -> Result<Vec<Self>, String> {
        let marks: Vec<Mark> =
            serde_json::from_value(value.clone()).map_err(|error| format!("its marks: {error}"))?;
        if marks.len() > Self::MAX_MARKS {
            return Err(format!(
                "it laid {} marks, and a message takes at most {}",
                marks.len(),
                Self::MAX_MARKS
            ));
        }
        for mark in &marks {
            let count = mark.text.chars().count();
            if count == 0 || count > Self::MAX_CHARS {
                return Err(format!(
                    "a mark names 1 to {} characters, and one named {count}",
                    Self::MAX_CHARS
                ));
            }
            crate::text::check(&mark.text).map_err(|why| format!("a mark: {why}"))?;
            match (&mark.url, mark.style) {
                (Some(url), MarkStyle::Link) if web_address(url) => {}
                (_, MarkStyle::Link) => {
                    return Err("a link mark's url is an http or https address".to_owned());
                }
                (Some(_), _) => return Err("only a link mark has a url".to_owned()),
                (None, _) => {}
            }
            if let Some(tooltip) = &mark.tooltip {
                check_tip(tooltip).map_err(|why| format!("a mark's tooltip: {why}"))?;
            }
            crate::text::check_colour("a mark's colour", mark.colour.as_deref())?;
            crate::text::check_colour("a mark's background", mark.background.as_deref())?;
            if mark.style == MarkStyle::Colour && mark.colour.is_none() && mark.background.is_none()
            {
                return Err("a colour mark names a colour or a background".to_owned());
            }
        }
        Ok(marks)
    }
}

/// Whether `url` is an `http` or `https` address with a host.
fn web_address(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"));
    rest.is_some_and(|rest| {
        !rest.is_empty()
            && !rest.starts_with(['/', '?', '#'])
            && url.len() <= 2048
            && !url.chars().any(char::is_whitespace)
    })
}

/// A tooltip's words: one line of 1 to [`Annotation::MAX_CHARS`] characters.
fn check_tip(tip: &str) -> Result<(), String> {
    let count = tip.trim().chars().count();
    if count == 0 || count > Annotation::MAX_CHARS {
        return Err(format!("it is 1 to {} characters", Annotation::MAX_CHARS));
    }
    crate::text::check(tip).map_err(str::to_owned)
}

/// A small picture a plugin sets into a message's text, before or after words
/// it says or a person it mentions: an avatar beside a mention, a flag beside
/// a country's name.
///
/// ```json
/// { "src": "https://cdn.discordapp.com/avatars/1/a.png", "mention": "1", "round": true }
/// { "src": "emoji:1234", "text": "France", "after": true, "tooltip": "a flag" }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InlinePicture {
    /// A Discord CDN address (`cdn.discordapp.com` or `media.discordapp.net`,
    /// fetched through Yapfast's own session) or `emoji:<id>` for a custom
    /// emoji's picture.
    pub src: String,
    /// The words it goes beside, every place the text says them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Or the person, by Discord id, whose mentions it goes beside.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mention: String,
    /// Or the role, by Discord id, whose mentions (`<@&id>`) it goes beside:
    /// the role's icon, as `servers.details` gives it, is what
    /// RoleMentionIcons sets there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub role: String,
    /// After the words instead of before them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub after: bool,
    /// Drawn in a circle, as an avatar is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub round: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tooltip: String,
}

/// A custom emoji's picture by id, as Discord's CDN serves it.
fn emoji_address(id: &str) -> Option<String> {
    (!id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("https://cdn.discordapp.com/emojis/{id}.webp?size=48"))
}

/// `src` as a picture Yapfast fetches through its own session: a Discord CDN
/// address as it is, `emoji:<id>` as the emoji's picture, anything else
/// `None`.
fn discord_picture(src: &str) -> Option<String> {
    if let Some(id) = src.strip_prefix("emoji:") {
        return emoji_address(id);
    }
    let lower = src.to_ascii_lowercase();
    [
        "https://cdn.discordapp.com/",
        "https://media.discordapp.net/",
    ]
    .iter()
    .any(|host| lower.starts_with(host))
    .then(|| src.to_owned())
    .filter(|src| web_address(src))
}

/// What a plugin adds to one of a message's reaction chips: the pictures of
/// some of the people who reacted, drawn small and round after the count as
/// WhoReacted draws them, a few words after those, and a line on hover.
///
/// ```json
/// { "key": "👍", "avatars": ["https://cdn.discordapp.com/avatars/1/a.png"], "text": "+3", "tooltip": "Ada, Bob and 3 others" }
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReactionChip {
    /// The reaction, as the message's `reactions` name it: the emoji itself
    /// for a unicode one, `name:id` for a custom one.
    pub key: String,
    /// Pictures drawn in the chip, each a Discord CDN address or
    /// `emoji:<id>`, at most [`Self::MAX_AVATARS`], overlapping as a stack of
    /// avatars does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub avatars: Vec<String>,
    /// A few words after the pictures ("+3"), at most [`Self::TEXT_CHARS`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// A line shown while the pointer is on the pictures: the names.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tooltip: String,
}

impl ReactionChip {
    /// The most chips one plugin adds to on one message.
    pub const MAX: usize = 20;
    /// The most pictures in one chip.
    pub const MAX_AVATARS: usize = 8;
    /// The most characters of a chip's words.
    pub const TEXT_CHARS: usize = 24;

    /// The addresses its pictures are fetched from, in order.
    pub fn addresses(&self) -> impl Iterator<Item = String> + '_ {
        self.avatars.iter().filter_map(|src| discord_picture(src))
    }

    /// A plugin's chips, checked: at most [`Self::MAX`], each naming a
    /// reaction, with pictures from Discord addresses, short words and a
    /// tooltip of one line.
    pub fn check_all(value: &serde_json::Value) -> Result<Vec<Self>, String> {
        let chips: Vec<ReactionChip> = serde_json::from_value(value.clone())
            .map_err(|error| format!("its reaction chips: {error}"))?;
        if chips.len() > Self::MAX {
            return Err(format!(
                "it decorated {} reactions, and a message takes {}",
                chips.len(),
                Self::MAX
            ));
        }
        for chip in &chips {
            if chip.key.is_empty() || chip.key.chars().count() > 64 {
                return Err("a reaction chip names the reaction by its key".to_owned());
            }
            if chip.avatars.len() > Self::MAX_AVATARS {
                return Err(format!(
                    "a reaction chip holds {} pictures at most",
                    Self::MAX_AVATARS
                ));
            }
            if let Some(src) = chip
                .avatars
                .iter()
                .find(|src| discord_picture(src).is_none())
            {
                return Err(format!(
                    "a reaction chip's picture `{src}` isn't a Discord address or emoji:<id>"
                ));
            }
            if chip.avatars.is_empty() && chip.text.is_empty() {
                return Err("a reaction chip adds pictures or words".to_owned());
            }
            if chip.text.chars().count() > Self::TEXT_CHARS {
                return Err("a reaction chip's words are too long".to_owned());
            }
            crate::text::check(&chip.text).map_err(|why| format!("a reaction chip: {why}"))?;
            if !chip.tooltip.is_empty() {
                check_tip(&chip.tooltip)
                    .map_err(|why| format!("a reaction chip's tooltip: {why}"))?;
            }
        }
        Ok(chips)
    }
}

impl InlinePicture {
    /// The most pictures one plugin sets into one message.
    pub const MAX: usize = 16;

    /// The address the picture is fetched from, or `None` for a source that
    /// isn't Discord's.
    pub fn address(&self) -> Option<String> {
        discord_picture(&self.src)
    }

    /// A plugin's pictures, checked: at most [`Self::MAX`], each from a
    /// Discord address and beside either some words or a mention.
    pub fn check_all(value: &serde_json::Value) -> Result<Vec<Self>, String> {
        let pictures: Vec<InlinePicture> = serde_json::from_value(value.clone())
            .map_err(|error| format!("its inline pictures: {error}"))?;
        if pictures.len() > Self::MAX {
            return Err(format!(
                "it set {} pictures, and a message takes {}",
                pictures.len(),
                Self::MAX
            ));
        }
        for picture in &pictures {
            if picture.address().is_none() {
                return Err(format!(
                    "an inline picture's src `{}` isn't a Discord address or emoji:<id>",
                    picture.src
                ));
            }
            let beside = [&picture.text, &picture.mention, &picture.role]
                .iter()
                .filter(|beside| !beside.is_empty())
                .count();
            if beside != 1 {
                return Err(
                    "an inline picture goes beside text, a mention or a role, one of them"
                        .to_owned(),
                );
            }
            if picture.text.chars().count() > Mark::MAX_CHARS {
                return Err("an inline picture's words are too long".to_owned());
            }
            crate::text::check(&picture.text).map_err(|why| format!("an inline picture: {why}"))?;
            if !picture.tooltip.is_empty() {
                check_tip(&picture.tooltip)
                    .map_err(|why| format!("an inline picture's tooltip: {why}"))?;
            }
        }
        Ok(pictures)
    }
}

/// A line shown while the pointer is over a link or a mention in a message:
/// where a short link really goes, who someone is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkTip {
    /// The address the message links to, as it says it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub link: String,
    /// Or the person, by Discord id, whose mentions it is for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mention: String,
    pub text: String,
}

impl LinkTip {
    /// The most tooltips one plugin gives one message.
    pub const MAX: usize = 16;

    /// A plugin's tooltips, checked: at most [`Self::MAX`], each for a link
    /// or a mention, one line of 1 to [`Annotation::MAX_CHARS`] characters.
    pub fn check_all(value: &serde_json::Value) -> Result<Vec<Self>, String> {
        let tips: Vec<LinkTip> = serde_json::from_value(value.clone())
            .map_err(|error| format!("its link tooltips: {error}"))?;
        if tips.len() > Self::MAX {
            return Err(format!(
                "it gave {} tooltips, and a message takes {}",
                tips.len(),
                Self::MAX
            ));
        }
        for tip in &tips {
            if tip.link.is_empty() == tip.mention.is_empty() {
                return Err("a link tooltip is for either a link or a mention".to_owned());
            }
            check_tip(&tip.text).map_err(|why| format!("a link tooltip: {why}"))?;
        }
        Ok(tips)
    }
}

/// One emoji hidden from a message's text, or shown as something else.
///
/// ```json
/// Words of a message's text a plugin shows as other words, on this screen
/// only: the message stays as it was sent, for everyone. Each `from` is found
/// in the text as Discord holds it, every time it appears, and shown as `to`,
/// which may be markdown and may be empty.
///
/// ```json
/// { "from": "https://example.com/?utm_source=x", "to": "https://example.com/" }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextReplace {
    pub from: String,
    #[serde(default)]
    pub to: String,
}

impl TextReplace {
    /// The most replacements one plugin makes in one message.
    pub const MAX: usize = 32;
    /// The longest `from`, in characters.
    pub const FROM_CHARS: usize = 500;
    /// The longest `to`, in characters: a message's own length.
    pub const TO_CHARS: usize = 4000;

    /// A plugin's replacements, checked: at most [`Self::MAX`], each with
    /// words to find, and nothing invisible put in their place.
    pub fn check_all(value: &serde_json::Value) -> Result<Vec<Self>, String> {
        let all: Vec<TextReplace> = serde_json::from_value(value.clone())
            .map_err(|error| format!("its replacements: {error}"))?;
        if all.len() > Self::MAX {
            return Err(format!(
                "it replaced {} pieces of a message, and a message takes {}",
                all.len(),
                Self::MAX
            ));
        }
        all.into_iter()
            .map(|each| {
                if each.from.is_empty() || each.from.chars().count() > Self::FROM_CHARS {
                    return Err(format!(
                        "a replacement's `from` is 1 to {} characters",
                        Self::FROM_CHARS
                    ));
                }
                if each.to.chars().count() > Self::TO_CHARS {
                    return Err(format!(
                        "a replacement's `to` is at most {} characters",
                        Self::TO_CHARS
                    ));
                }
                Ok(TextReplace {
                    to: crate::text::strip(&each.to),
                    from: each.from,
                })
            })
            .collect()
    }

    /// `text` with every replacement made, in order; the text itself when
    /// none finds anything.
    pub fn apply<'a>(text: &'a str, all: &[&TextReplace]) -> std::borrow::Cow<'a, str> {
        let mut out = std::borrow::Cow::Borrowed(text);
        for each in all {
            if out.contains(each.from.as_str()) {
                out = std::borrow::Cow::Owned(out.replace(each.from.as_str(), &each.to));
            }
        }
        out
    }
}

/// The most links one plugin names in one message for `hide_links` or
/// `sticker_links`.
pub const MAX_LINKS: usize = 16;
/// The longest link it may name.
pub const LINK_CHARS: usize = 2048;

/// A plugin's `hide_links` or `sticker_links`, checked: at most
/// [`MAX_LINKS`] web addresses (`http` or `https`), each one line.
pub fn check_links(value: &serde_json::Value) -> Result<Vec<String>, String> {
    let links: Vec<String> =
        serde_json::from_value(value.clone()).map_err(|error| format!("its links: {error}"))?;
    if links.len() > MAX_LINKS {
        return Err(format!(
            "it named {} links of a message, and a message takes {MAX_LINKS}",
            links.len()
        ));
    }
    for link in &links {
        let web = link.starts_with("https://") || link.starts_with("http://");
        if !web || link.chars().count() > LINK_CHARS || link.chars().any(char::is_whitespace) {
            return Err(format!("`{link}` isn't a web address of one line"));
        }
    }
    Ok(links)
}

/// { "emoji": "\u2764" }
/// { "emoji": ":kekw:", "with": "lol" }
/// { "emoji": "1234", "with_emoji": "5678" }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmojiSwap {
    /// A custom emoji's id or `:name:`, or a Unicode emoji as it is typed.
    pub emoji: String,
    /// Text in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
    /// Or another custom emoji's picture in its place, by id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with_emoji: Option<String>,
}

impl EmojiSwap {
    /// The most emoji one plugin swaps in one message.
    pub const MAX: usize = 64;
    /// The longest text an emoji becomes.
    pub const MAX_CHARS: usize = 32;

    /// The custom emoji it names by id, when it names one so.
    pub fn id(&self) -> Option<&str> {
        let id = self.emoji.as_str();
        (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
    }

    /// The picture's address of `with_emoji`, when it has one.
    pub fn replacement(&self) -> Option<String> {
        emoji_address(self.with_emoji.as_deref()?)
    }

    /// A plugin's swaps, checked: at most [`Self::MAX`], each naming an emoji
    /// and becoming nothing, a few words or another custom emoji.
    pub fn check_all(value: &serde_json::Value) -> Result<Vec<Self>, String> {
        let swaps: Vec<EmojiSwap> =
            serde_json::from_value(value.clone()).map_err(|error| format!("its emoji: {error}"))?;
        if swaps.len() > Self::MAX {
            return Err(format!(
                "it swapped {} emoji, and a message takes {}",
                swaps.len(),
                Self::MAX
            ));
        }
        for swap in &swaps {
            let count = swap.emoji.chars().count();
            if count == 0 || count > Mark::MAX_CHARS {
                return Err("an emoji swap names an emoji".to_owned());
            }
            crate::text::check(&swap.emoji).map_err(|why| format!("an emoji swap: {why}"))?;
            if swap.with.is_some() && swap.with_emoji.is_some() {
                return Err("an emoji becomes text or another emoji, not both".to_owned());
            }
            if let Some(with) = &swap.with {
                if with.chars().count() > Self::MAX_CHARS {
                    return Err(format!(
                        "an emoji becomes at most {} characters",
                        Self::MAX_CHARS
                    ));
                }
                crate::text::check(with).map_err(|why| format!("an emoji swap: {why}"))?;
            }
            if swap.with_emoji.is_some() && swap.replacement().is_none() {
                return Err("an emoji swap's with_emoji is a custom emoji's id".to_owned());
            }
        }
        Ok(swaps)
    }
}

#[cfg(test)]
mod decoration_tests {
    use super::*;

    /// A chip names a reaction and adds pictures from Discord or short words;
    /// a wrong one is refused with the others.
    #[test]
    fn reaction_chips_name_a_reaction_and_hold_a_few_discord_pictures() {
        let parsed = Decoration::parse(serde_json::json!({
            "reactions": [{ "key": "\u{1f44d}", "avatars": ["https://cdn.discordapp.com/avatars/1/a.png", "emoji:12"], "text": "+3" }]
        }))
        .expect("an answer");
        let chips = ReactionChip::check_all(parsed.reactions.as_ref().unwrap()).unwrap();
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].addresses().count(), 2);
        for wrong in [
            serde_json::json!([{ "key": "", "text": "+3" }]),
            serde_json::json!([{ "key": "x" }]),
            serde_json::json!([{ "key": "x", "avatars": ["https://example.com/a.png"] }]),
            serde_json::json!([{ "key": "x", "avatars": vec!["emoji:1"; 9] }]),
            serde_json::json!([{ "key": "x", "text": "a".repeat(25) }]),
            serde_json::json!([{ "key": "x", "text": "+1", "extra": 1 }]),
        ] {
            assert!(ReactionChip::check_all(&wrong).is_err(), "{wrong}");
        }
        let many: Vec<_> = (0..21)
            .map(|n| serde_json::json!({ "key": n.to_string(), "text": "+1" }))
            .collect();
        assert!(ReactionChip::check_all(&serde_json::json!(many)).is_err());
    }

    #[test]
    fn author_badges_are_short_and_few() {
        let parsed = Decoration::parse(serde_json::json!({ "author": [{ "text": "MOD" }] }))
            .expect("an answer");
        let badges = AuthorBadge::check_all(parsed.author.as_ref().unwrap()).unwrap();
        assert_eq!(badges[0].tone, "accent");
        for wrong in [
            serde_json::json!([{ "text": "" }]),
            serde_json::json!([{ "text": "x".repeat(25) }]),
            serde_json::json!([{ "text": "a" }, { "text": "b" }, { "text": "c" }, { "text": "d" }, { "text": "e" }]),
            serde_json::json!([{ "text": "a", "tone": "link" }]),
        ] {
            assert!(AuthorBadge::check_all(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn an_author_badge_may_be_pictures_alone() {
        let one = serde_json::json!([{ "images": [
            { "src": "https://cdn.discordapp.com/badge-icons/a.png", "tooltip": "Early Supporter" },
            { "src": "https://cdn.discordapp.com/badge-icons/b.png" }
        ] }]);
        let badges = AuthorBadge::check_all(&one).unwrap();
        assert_eq!(badges[0].images.len(), 2);
        assert_eq!(badges[0].images[0].tooltip, "Early Supporter");
        for wrong in [
            serde_json::json!([{ "images": [{ "src": "http://cdn.discordapp.com/a.png" }] }]),
            serde_json::json!([{ "images": [{ "src": "file:///etc/passwd" }] }]),
            serde_json::json!([{ "images": [{ "src": "https://x.test/a.png", "tooltip": "x".repeat(121) }] }]),
            serde_json::json!([{ "images": (0..25).map(|i| serde_json::json!({ "src": format!("https://x.test/{i}.png") })).collect::<Vec<_>>() }]),
            serde_json::json!([{ "images": [] }]),
        ] {
            assert!(AuthorBadge::check_all(&wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn new_marks_pictures_tips_and_emoji_check_out() {
        let marks = serde_json::json!([
            { "text": "secret", "style": "spoiler" },
            { "text": "docs", "style": "link", "url": "https://example.com/a", "tooltip": "the docs" },
            { "text": "yay", "style": "rainbow" },
        ]);
        let checked = Mark::check_all(&marks).unwrap();
        assert!(checked[2].style.moves() && !checked[0].style.moves());
        for wrong in [
            serde_json::json!([{ "text": "a", "style": "link" }]),
            serde_json::json!([{ "text": "a", "style": "link", "url": "javascript:alert(1)" }]),
            serde_json::json!([{ "text": "a", "style": "bold", "url": "https://example.com" }]),
            serde_json::json!([{ "text": "a", "style": "bold", "tooltip": "" }]),
        ] {
            assert!(Mark::check_all(&wrong).is_err(), "{wrong}");
        }
        let pictures = InlinePicture::check_all(&serde_json::json!([
            { "src": "emoji:12", "text": "France", "after": true },
            { "src": "https://cdn.discordapp.com/avatars/1/a.png", "mention": "1", "round": true },
            { "src": "https://cdn.discordapp.com/role-icons/30/i.png", "role": "30" },
        ]))
        .unwrap();
        assert_eq!(pictures[2].role, "30");
        assert_eq!(
            pictures[0].address().as_deref(),
            Some("https://cdn.discordapp.com/emojis/12.webp?size=48")
        );
        for wrong in [
            serde_json::json!([{ "src": "https://example.com/a.png", "text": "a" }]),
            serde_json::json!([{ "src": "emoji:x", "text": "a" }]),
            serde_json::json!([{ "src": "emoji:1" }]),
            serde_json::json!([{ "src": "emoji:1", "text": "a", "mention": "2" }]),
            serde_json::json!([{ "src": "emoji:1", "role": "3", "mention": "2" }]),
        ] {
            assert!(InlinePicture::check_all(&wrong).is_err(), "{wrong}");
        }
        assert!(
            LinkTip::check_all(&serde_json::json!([{ "link": "https://a.b", "text": "x" }]))
                .is_ok()
        );
        assert!(LinkTip::check_all(&serde_json::json!([{ "text": "x" }])).is_err());
        let swaps = EmojiSwap::check_all(&serde_json::json!([
            { "emoji": "12" },
            { "emoji": ":kekw:", "with": "lol" },
            { "emoji": "\u{2764}", "with_emoji": "34" },
        ]))
        .unwrap();
        assert_eq!(swaps[0].id(), Some("12"));
        assert!(
            swaps[2]
                .replacement()
                .is_some_and(|url| url.contains("/emojis/34."))
        );
        assert!(
            EmojiSwap::check_all(
                &serde_json::json!([{ "emoji": "a", "with": "b", "with_emoji": "1" }])
            )
            .is_err()
        );
        let parsed =
            Decoration::parse(serde_json::json!({ "emoji": [{ "emoji": "12" }] })).unwrap();
        assert!(parsed.emoji.is_some(), "emoji alone is an answer");
    }

    #[test]
    fn a_bare_tree_is_still_a_decoration() {
        let tree = serde_json::json!({ "rows": [{ "cells": [{ "kind": "text", "text": "hi" }] }] });
        let parsed = Decoration::parse(tree.clone()).unwrap();
        assert_eq!(parsed.tree, Some(tree));
        assert!(!parsed.hide && !parsed.hide_media);
    }

    #[test]
    fn hiding_media_or_a_row_is_an_answer_on_its_own() {
        let parsed = Decoration::parse(serde_json::json!({ "hide_media": true })).unwrap();
        assert!(parsed.hide_media);
        let blurred = Decoration::parse(serde_json::json!({ "blur_media": true })).unwrap();
        assert!(blurred.blur_media && !blurred.hide_media);
        assert!(blurred.blur_label.is_empty(), "the spoiler's own word");
        let collapsed =
            Decoration::parse(serde_json::json!({ "hide": true, "collapse": true })).unwrap();
        assert!(collapsed.hide && collapsed.collapse && !blurred.collapse);
        let worded = Decoration::parse(serde_json::json!({
            "blur_media": true,
            "blur_label": "  NSFW\n content that goes on past twenty four characters ",
        }))
        .unwrap();
        assert_eq!(worded.blur_label, "NSFW content that goes");
        assert_eq!(parsed.tree, None);
        assert!(
            !Decoration::parse(serde_json::json!({ "hide": true }))
                .unwrap()
                .hide_media
        );
        let both =
            Decoration::parse(serde_json::json!({ "hide": true, "hide_media": false })).unwrap();
        assert!(both.hide && !both.hide_media);
    }

    #[test]
    fn an_annotation_or_marks_are_an_answer_on_their_own() {
        let parsed = Decoration::parse(serde_json::json!({
            "annotation": { "text": "hello (French)" },
            "marks": [{ "text": "bonjour", "style": "highlight" }],
        }))
        .unwrap();
        assert!(parsed.tree.is_none() && !parsed.hide);
        let annotation = Annotation::check(parsed.annotation.as_ref().unwrap()).unwrap();
        assert_eq!(
            annotation.tone, "muted",
            "an annotation is muted unless it says"
        );
        let marks = Mark::check_all(parsed.marks.as_ref().unwrap()).unwrap();
        assert_eq!(marks[0].style, MarkStyle::Highlight);
    }

    #[test]
    fn an_author_badge_may_wear_a_status_dot_s_colour() {
        for tone in ["status_online", "status_idle", "status_dnd", "danger"] {
            let badges = AuthorBadge::check_all(
                &serde_json::json!([{ "text": "", "icon": "platform-vr", "tone": tone }]),
            );
            assert!(badges.is_ok(), "{tone}: {badges:?}");
        }
        assert!(
            AuthorBadge::check_all(&serde_json::json!([{ "text": "x", "tone": "status_other" }]))
                .is_err()
        );
    }

    #[test]
    fn an_annotation_is_one_short_line_in_a_tone_that_isn_t_yapfast_s() {
        let check = |value: serde_json::Value| Annotation::check(&value);
        assert!(check(serde_json::json!({ "text": "" })).is_err());
        assert!(check(serde_json::json!({ "text": "a\nb" })).is_err());
        assert!(
            check(serde_json::json!({ "text": "x".repeat(Annotation::MAX_CHARS + 1) })).is_err()
        );
        assert!(check(serde_json::json!({ "text": "moc.elgoog\u{202E}" })).is_err());
        assert!(
            check(serde_json::json!({ "text": "ok", "tone": "danger" })).is_err(),
            "danger is Yapfast's own tone"
        );
        assert!(
            check(serde_json::json!({ "text": "ok", "author": "someone else" })).is_err(),
            "an annotation has no field that reaches the author"
        );
        assert!(check(serde_json::json!({ "text": "ok", "tone": "accent" })).is_ok());
    }

    #[test]
    fn marks_are_capped_and_name_words_rather_than_change_them() {
        let many: Vec<serde_json::Value> = (0..=Mark::MAX_MARKS)
            .map(|_| serde_json::json!({ "text": "a", "style": "bold" }))
            .collect();
        assert!(Mark::check_all(&serde_json::Value::Array(many)).is_err());
        assert!(Mark::check_all(&serde_json::json!([{ "text": "", "style": "bold" }])).is_err());
        assert!(
            Mark::check_all(&serde_json::json!([{ "text": "a", "style": "danger" }])).is_err(),
            "no mark wears Yapfast's danger tone"
        );
        assert!(
            Mark::check_all(&serde_json::json!([{ "text": "a", "style": "bold", "replace": "b" }]))
                .is_err(),
            "a mark has no field that changes the words"
        );
    }

    #[test]
    fn nothing_and_nonsense_are_no_answer() {
        assert!(Decoration::parse(serde_json::Value::Null).is_none());
        assert!(Decoration::parse(serde_json::json!({})).is_none());
        assert!(Decoration::parse(serde_json::json!("hello")).is_none());
        assert!(Decoration::parse(serde_json::json!({ "hide": "yes" })).is_none());
    }
}

/// it needs to decide whether it does.
///
/// It is the row's own summary and no more: a plugin that wants the whole
/// message reads it with `messages.get`, which is what `messages.read` is for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecorateRequest {
    pub room: String,
    pub message: String,
    /// Who wrote it, by id: the person id every surface sends (a bare
    /// Discord snowflake), never their name.
    pub author: String,
    /// The name the row shows for them, which two people may share.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author_name: String,
    /// What it says, before any plugin changed the display: names for its
    /// mentions, `:name:` for its custom emoji, as the row shows it.
    pub body: String,
    /// What it says as Discord holds it: `<@id>`, `<@&role>`, `<#channel>`,
    /// `<:name:id>` and `<a:name:id>`, as `MessageView::body_raw` has it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body_raw: String,
    /// Whether this account wrote it.
    pub own: bool,
    /// Among its conversation's pinned messages.
    #[serde(default)]
    pub pinned: bool,
    /// The ids of the stickers it carries.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stickers: Vec<String>,
    /// The row above it in the timeline, by message and by its author's id
    /// (bare), as the timeline Yapfast keeps has them; empty for the first
    /// row kept, or when the row above is a notice (a join, a pin).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub previous_message: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub previous_author: String,
    /// The row starts a group: it shows its author's name and avatar, rather
    /// than following one of the same author's within seven minutes (a reply
    /// and a message with an app's `used` line start one too). What
    /// BetterBlockedUsers folds a run of blocked rows by.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub first_of_group: bool,
}

/// What `yf_member_decorate` is given: someone in the open room's member list,
/// with what decides whether a plugin badges them.
///
/// It is one person's place in the list and no more: a plugin that wants the
/// whole member reads them with `people.get`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecorateMemberRequest {
    /// The server the list is of; empty for a direct message.
    #[serde(default)]
    pub server: String,
    pub room: String,
    /// The person, by id.
    pub member: String,
    /// Their display name in this room.
    pub name: String,
    /// Whether it is this account.
    pub own: bool,
    /// A Discord application's account.
    pub bot: bool,
    /// The ids of the roles they have here; empty where unknown.
    #[serde(default)]
    pub roles: Vec<String>,
    /// Those roles' names, in the same order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub role_names: Vec<String>,
    /// Whether they own the server.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owner: bool,
    /// Their server-wide permission bits, from @everyone and their roles, as
    /// Discord writes them: a decimal string. Empty where unknown.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub permissions: String,
}

/// What a plugin badges a person in the member list with: a few characters and
/// a tone, not a tree. The parent caps and checks it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MemberBadge {
    #[serde(default)]
    pub text: String,
    /// `normal`, `muted`, `accent`, `success`, `warning` or `danger`, as a
    /// widget tree's cells name theirs.
    #[serde(default)]
    pub tone: String,
    /// A colour of its own, `#rrggbb`, in place of the tone's, and its words'.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_colour: Option<String>,
    /// As an author badge's: `solid`, `tint` or `plain` ([`BadgeLook`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub look: String,
    /// As an author badge's: one of Yapfast's icons, alone when there are no
    /// words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    /// As an author badge's: pictures after the words, each with its own
    /// words on hover (`BadgePicture`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<BadgePicture>,
    /// A word on hover, before whose plugin it is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tooltip: String,
    /// More badges of the same plugin after this one, each with its own tone
    /// and tooltip: one icon per platform, as Discord's own indicators are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<MemberBadge>,
}

/// The helper's report to the parent.
/// The operating system's sandbox around the helper, as it reported it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sandbox {
    /// The parts that are on, such as `landlock v4` and `seccomp`.
    #[serde(default)]
    pub applied: Vec<String>,
    /// Why a part is off, a sentence each.
    #[serde(default)]
    pub missing: Vec<String>,
}

impl Sandbox {
    /// Whether every part the platform has is on.
    pub fn complete(&self) -> bool {
        !self.applied.is_empty() && self.missing.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromHelper {
    /// The answer to [`ToHelper::Hello`]: the helper's own version, and how
    /// far the operating system confines it.
    Ready {
        api: u32,
        version: String,
        /// Missing from a helper older than the sandbox, which reads as no
        /// sandbox at all.
        #[serde(default)]
        sandbox: Sandbox,
    },
    /// A guest wants something from the parent, which answers with
    /// [`ToHelper::Return`] for the same `call`. The id lives here rather than
    /// in the frame header, because the helper hands its outbox to the runtime
    /// and only the runtime knows which call it is answering.
    Call {
        plugin: PluginId,
        /// The guest's own number for this call, which it was told to expect
        /// the answer under when `yf_call` answered `pending`.
        call: u64,
        request: HostCall,
    },
    /// The instance is up; `state` is what the last `yf_deactivate` handed on.
    Activated {
        plugin: PluginId,
        state: Option<String>,
        memory_pages: u32,
    },
    /// The instance is gone; `state` is its hand-off for the next activation.
    Deactivated {
        plugin: PluginId,
        state: Option<String>,
    },
    /// A chain's final answer, the plugins that failed on the way, and the
    /// plugin that answered, when one changed or stopped the subject.
    HookDone {
        outcome: HookOutcome,
        failures: Vec<(PluginId, Fault)>,
        /// Which plugin produced `outcome`, for a parent that has to ask what
        /// its manifest allows. Absent for a chain nobody answered into.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<PluginId>,
    },
    /// A command's answer.
    CommandDone {
        plugin: PluginId,
        outcome: CommandOutcome,
    },
    /// An export's answer to [`ToHelper::Invoke`]: its bytes, base64, or the
    /// fault that stopped it, which the parent reports to the caller.
    Invoked {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answer_base64: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fault: Option<Fault>,
    },
    /// What a plugin drew under a message, as `yf_decorate` answered: a widget
    /// tree, or nothing when it drew none. The parent checks the tree before
    /// anything shows it.
    Decorated {
        plugin: PluginId,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tree: Option<serde_json::Value>,
        /// Hide the row, and hide its pictures, from view. Display only, and
        /// both need `messages.filter`; the parent drops them otherwise.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        hide: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        hide_media: bool,
        /// Cover its pictures until clicked: `messages.filter` too.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        blur_media: bool,
        /// What that cover says, instead of "SPOILER".
        #[serde(default, skip_serializing_if = "String::is_empty")]
        blur_label: String,
        /// A hidden row leaves a placeholder.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        collapse: bool,
        /// Hide its embeds: `messages.filter` too.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        hide_embeds: bool,
        /// A line under the text, unchecked: the parent checks it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        annotation: Option<serde_json::Value>,
        /// Styles over the text's words, unchecked: the parent checks them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        marks: Option<serde_json::Value>,
        /// Badges on the author's line, unchecked: the parent checks them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<serde_json::Value>,
        /// Pictures set into the text, unchecked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pictures: Option<serde_json::Value>,
        /// Tooltips over links and mentions, unchecked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tooltips: Option<serde_json::Value>,
        /// Words shown as other words, unchecked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        replace: Option<serde_json::Value>,
        /// Emoji hidden or swapped, unchecked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emoji: Option<serde_json::Value>,
        /// Pictures and words on its reaction chips, unchecked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reactions: Option<serde_json::Value>,
        /// Links whose previews are hidden, unchecked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hide_links: Option<serde_json::Value>,
        /// Links whose pictures show as stickers, unchecked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sticker_links: Option<serde_json::Value>,
    },
    /// How a plugin answered about one person, as `yf_identity` returned it, or
    /// nothing when it said nothing. The parent checks the answer, and keeps it
    /// under the pair it was asked about.
    Identity {
        plugin: PluginId,
        /// The person and the server the parent asked about, echoed back so an
        /// answer that arrives late still files where it belongs.
        person: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        identity: Option<Identity>,
    },
    /// What a plugin coloured one code block, as `yf_code_block` answered: the
    /// spans, or nothing when it drew none. The parent checks that they spell
    /// the block before anything shows them.
    CodeBlock {
        plugin: PluginId,
        /// The block, by the content hash it was asked about with.
        block: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spans: Option<Vec<crate::code::Span>>,
    },
    /// What a plugin badges a person in the member list with, as
    /// `yf_member_decorate` answered: unchecked, so the parent checks it.
    MemberDecorated {
        plugin: PluginId,
        member: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        badge: Option<serde_json::Value>,
    },
    /// An event batch finished; nothing to report.
    EventDone { plugin: PluginId },
    /// A plugin's state changed, for the page and the parent's registry.
    Status {
        plugin: PluginId,
        status: PluginStatus,
    },
    /// An instance was discarded, and why.
    Fault { plugin: PluginId, fault: Fault },
    /// A line of a plugin's log.
    Log { plugin: PluginId, record: LogRecord },
    /// The processor time a plugin's code has taken since its helper started,
    /// in microseconds, how many calls into it ran, and what its instances
    /// hold in linear memory now, for the plugin's page. Sent at most once a
    /// second per plugin while it runs, and once more within a second of its
    /// last call or of its instance going; a parent that doesn't show it drops
    /// it.
    Usage {
        plugin: PluginId,
        cpu_micros: u64,
        /// Calls into its code: events, hooks, decorations, answers.
        #[serde(default)]
        calls: u64,
        /// Its linear memory in bytes, where the runtime can tell.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        memory_bytes: Option<u64>,
    },
    /// The helper is exiting, and why.
    Bye { reason: String },
}

/// The guest exports the helper requires, in the order a PDK generates them.
///
/// A guest that doesn't export one gets [`FaultKind::BadModule`] at activation,
/// so a PDK that forgets `yf_event` fails early and clearly rather than on the
/// first message. `yf_decorate` is not here: drawing beside a row is the
/// interface half of the API, which doesn't exist yet.
pub const EXPORTS: [&str; 5] = [
    "yf_activate",
    "yf_deactivate",
    "yf_event",
    "yf_hook",
    "yf_command",
];

/// The host functions a guest imports.
///
/// `yf_call` is a request with an answer; `yf_post` is fire and forget, so a
/// plugin can log or publish without waiting.
pub const IMPORTS: [&str; 2] = ["yf_call", "yf_post"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hook::HookKind;

    #[test]
    fn a_hello_round_trips() {
        let hello = ToHelper::Hello {
            api: crate::API_VERSION,
        };
        let text = serde_json::to_string(&hello).unwrap();
        assert_eq!(text, "{\"t\":\"hello\",\"api\":1}");
        assert_eq!(serde_json::from_str::<ToHelper>(&text).unwrap(), hello);
    }

    #[test]
    fn a_limits_frame_round_trips() {
        let limits = ToHelper::Limits {
            memory_mib: 128,
            idle_minutes: 1,
        };
        let text = serde_json::to_string(&limits).unwrap();
        assert_eq!(
            text,
            "{\"t\":\"limits\",\"memory_mib\":128,\"idle_minutes\":1}"
        );
        assert_eq!(serde_json::from_str::<ToHelper>(&text).unwrap(), limits);
    }

    #[test]
    fn a_fault_carries_a_kind_and_a_sentence() {
        let fault = Fault {
            kind: FaultKind::OutOfMemory,
            reason: "ran out of its 16 MiB".into(),
        };
        let report = FromHelper::Fault {
            plugin: PluginId::parse("com.example.word-filter").unwrap(),
            fault,
        };
        let text = serde_json::to_string(&report).unwrap();
        assert!(text.contains("out_of_memory"));
        assert_eq!(serde_json::from_str::<FromHelper>(&text).unwrap(), report);
    }

    #[test]
    fn a_hook_request_names_its_hook_and_plugin() {
        let request = ToHelper::Hook {
            blockers: vec![],
            chain: vec![PluginId::parse("com.example.word-filter").unwrap()],
            request: HookRequest {
                hook: HookKind::MessagePreSend,
                subject: crate::hook::HookSubject::Draft(crate::hook::Draft {
                    room: "room-1".into(),
                    body: "hi".into(),
                    reply_to: None,
                    attachments: Vec::new(),
                    reply_ping: None,
                    ..Default::default()
                }),
            },
        };
        let text = serde_json::to_string(&request).unwrap();
        assert!(text.contains("\"message_pre_send\""));
        assert_eq!(serde_json::from_str::<ToHelper>(&text).unwrap(), request);
    }
}

#[cfg(test)]
mod replace_tests {
    use super::TextReplace;

    /// Replacements are checked whole and made in order, every time each
    /// appears; nothing found leaves the text as it was.
    #[test]
    fn words_are_shown_as_other_words() {
        let all = TextReplace::check_all(&serde_json::json!([
            { "from": "?utm_source=x", "to": "" },
            { "from": "teh", "to": "the" },
        ]))
        .expect("replacements");
        let all: Vec<&TextReplace> = all.iter().collect();
        assert_eq!(
            TextReplace::apply("teh link https://a.b/?utm_source=x and teh end", &all),
            "the link https://a.b/ and the end"
        );
        assert!(matches!(
            TextReplace::apply("nothing here", &all),
            std::borrow::Cow::Borrowed(_)
        ));
        assert!(TextReplace::check_all(&serde_json::json!([{ "from": "" }])).is_err());
        let many: Vec<serde_json::Value> = (0..33)
            .map(|n| serde_json::json!({ "from": n.to_string() }))
            .collect();
        assert!(TextReplace::check_all(&serde_json::Value::Array(many)).is_err());
    }
}
