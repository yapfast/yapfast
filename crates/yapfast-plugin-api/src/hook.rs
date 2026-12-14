//! The hooks a plugin intercepts, and the budgets they must fit in.
//!
//! A hook is on the path the person is waiting on, so it has a deadline, and it
//! fails open: a plugin that traps, runs late or answers nonsense leaves the
//! message as it was. Only a plugin that says
//! `"on_failure": "block"` may stop one, which needs `messages.intercept` and
//! shows in the consent dialog.

use serde::{Deserialize, Serialize};

use crate::event::AttachmentView;

/// A hook a plugin can subscribe to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookKind {
    /// Before an outgoing message is sent.
    MessagePreSend,
    /// Before an edit is sent.
    MessagePreEdit,
    /// The typing indicator, before it is sent.
    TypingPreSend,
    /// A file, before it is uploaded.
    AttachmentPreUpload,
    /// An activity, before it is published.
    ActivityPrePublish,
    /// A link the person clicked, before the leaving dialog: a plugin may
    /// offer to open it in an app, as a second button beside Visit site.
    LinkOpen,
    /// What the quick switcher found for a search, before it is shown: a
    /// plugin may reorder it or leave places out.
    SwitcherRank,
    /// A notification about a message, before it shows: a plugin may retitle
    /// it, rewrite it, show it through Do Not Disturb, or keep it from
    /// showing.
    NotificationPreShow,
    /// A toast or notification another plugin posts (`ui.toast`,
    /// `notify.send`), before it shows: a plugin may retitle it, rewrite it,
    /// or keep it from showing. The plugin that posted it isn't asked.
    ToastPreShow,
    /// The person leaving the call this account is in, before it closes: a
    /// plugin may play a soundboard sound into it first, as Discord's
    /// ExitSounds does in its `disconnect()` patch. Nothing in it changes,
    /// and the call closes whatever a plugin answers.
    VoicePreLeave,
}

impl HookKind {
    /// The hooks this build hands to a chain, which is every one.
    ///
    /// `activity_pre_publish` is asked by `yapfast-discord`'s session through
    /// the filter the application installs (`presence_filter.rs`) before it
    /// publishes the account's activities. The bridge's test holds this list
    /// to [`HookKind::ALL`].
    pub const DISPATCHED: [HookKind; 10] = [
        HookKind::MessagePreSend,
        HookKind::ActivityPrePublish,
        HookKind::MessagePreEdit,
        HookKind::TypingPreSend,
        HookKind::AttachmentPreUpload,
        HookKind::LinkOpen,
        HookKind::SwitcherRank,
        HookKind::NotificationPreShow,
        HookKind::ToastPreShow,
        HookKind::VoicePreLeave,
    ];

    /// Every hook kind.
    pub const ALL: [HookKind; 10] = [
        HookKind::MessagePreSend,
        HookKind::MessagePreEdit,
        HookKind::TypingPreSend,
        HookKind::AttachmentPreUpload,
        HookKind::ActivityPrePublish,
        HookKind::LinkOpen,
        HookKind::SwitcherRank,
        HookKind::NotificationPreShow,
        HookKind::ToastPreShow,
        HookKind::VoicePreLeave,
    ];

    /// The name a manifest writes, without the prefix.
    pub fn as_str(self) -> &'static str {
        match self {
            HookKind::MessagePreSend => "message_pre_send",
            HookKind::MessagePreEdit => "message_pre_edit",
            HookKind::TypingPreSend => "typing_pre_send",
            HookKind::AttachmentPreUpload => "attachment_pre_upload",
            HookKind::ActivityPrePublish => "activity_pre_publish",
            HookKind::LinkOpen => "link_open",
            HookKind::SwitcherRank => "switcher_rank",
            HookKind::NotificationPreShow => "notification_pre_show",
            HookKind::ToastPreShow => "toast_pre_show",
            HookKind::VoicePreLeave => "voice_pre_leave",
        }
    }

    /// The capability that lets a plugin intercept this.
    pub fn capability(self) -> crate::capability::Capability {
        use crate::capability::Capability;
        match self {
            HookKind::MessagePreSend | HookKind::MessagePreEdit => Capability::MessagesIntercept,
            HookKind::TypingPreSend => Capability::TypingIntercept,
            HookKind::AttachmentPreUpload => Capability::UploadsIntercept,
            HookKind::ActivityPrePublish => Capability::PresenceWrite,
            HookKind::LinkOpen => Capability::LinksOffer,
            HookKind::SwitcherRank => Capability::SwitcherRank,
            HookKind::NotificationPreShow => Capability::NotificationsIntercept,
            HookKind::ToastPreShow => Capability::NotificationsIntercept,
            // A hook's chain is every plugin with its capability: this one is
            // for playing into the call before it closes, so only the plugins
            // that may are asked, and a leave waits on no other.
            HookKind::VoicePreLeave => Capability::VoiceSoundboard,
        }
    }

    /// What this hook must answer within.
    pub fn budget(self) -> Budget {
        match self {
            HookKind::MessagePreSend | HookKind::MessagePreEdit => Budget {
                lane: Lane::Interactive,
                per_plugin_ms: 25,
                chain_ms: Some(100),
            },
            HookKind::TypingPreSend => Budget {
                lane: Lane::Interactive,
                per_plugin_ms: 10,
                chain_ms: Some(25),
            },
            HookKind::AttachmentPreUpload => Budget {
                lane: Lane::Interactive,
                per_plugin_ms: 50,
                chain_ms: Some(150),
            },
            HookKind::ActivityPrePublish => Budget {
                lane: Lane::Background,
                per_plugin_ms: 25,
                chain_ms: Some(100),
            },
            // The leaving dialog is on screen while the plugins answer, so the
            // person waits on nothing; an offer later than this isn't shown.
            HookKind::LinkOpen => Budget {
                lane: Lane::Interactive,
                per_plugin_ms: 50,
                chain_ms: Some(150),
            },
            // The list shows at once in Yapfast's own order, and a ranking
            // that comes later than this is let go rather than moving rows
            // under the person's keys.
            HookKind::SwitcherRank => Budget {
                lane: Lane::Interactive,
                per_plugin_ms: 30,
                chain_ms: Some(60),
            },
            // Nobody waits on a notification to the millisecond; one that
            // waited longer than this would read as late.
            // A plugin's toast is a notification's cousin: the same budget.
            HookKind::NotificationPreShow | HookKind::ToastPreShow => Budget {
                lane: Lane::Interactive,
                per_plugin_ms: 50,
                chain_ms: Some(150),
            },
            // The person waits on the call closing: long enough for a plugin
            // to make a call the window answers (`voice.soundboard_play`),
            // short enough that leaving never reads as stuck. A sound sent
            // here is waited for by the call itself, not by this budget.
            HookKind::VoicePreLeave => Budget {
                lane: Lane::Interactive,
                per_plugin_ms: 250,
                chain_ms: Some(500),
            },
        }
    }
}

impl std::fmt::Display for HookKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Which queue a call goes in: one the person waits on, or one they don't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lane {
    Interactive,
    Background,
}

/// How long a hook may take: per plugin, and for the whole chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub lane: Lane,
    pub per_plugin_ms: u64,
    /// `None` when the hook is asynchronous and no one waits for it.
    pub chain_ms: Option<u64>,
}

/// The thing a hook is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookSubject {
    /// Text about to be sent.
    Draft(Draft),
    /// A typing indicator about to be sent, which a plugin may withhold.
    Typing(TypingPending),
    Attachment(AttachmentPending),
    /// An activity about to be published, as its JSON.
    Activity(serde_json::Value),
    /// A link the person clicked, and the offer a plugin answers with.
    Link(LinkPending),
    /// What the quick switcher found, which a plugin answers in its order.
    Switcher(SwitcherPending),
    /// A notification about to show, which a plugin answers as it should.
    Notification(NotificationPending),
    /// A toast or notification another plugin posts, about to show, which a
    /// plugin answers as it should.
    Toast(ToastPending),
    /// The call the person is leaving, before it closes.
    VoiceLeave(VoiceLeavePending),
}

/// `voice_pre_leave`'s subject: the call the person is leaving. A plugin
/// answers `unchanged`: the call closes as the chain ends, whatever it says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceLeavePending {
    /// The call's room: `discord:<guild>:<channel>`, or `discord:@me:<channel>`
    /// for a DM's call.
    pub room: String,
}

/// A notification about a message, before it shows: who wrote where, what
/// Yapfast would title and say, and whether Do Not Disturb holds it back.
///
/// A plugin answers `changed` with the same notification and its own `title`,
/// `body`, `show` (`true` shows it through Do Not Disturb, `false` keeps it
/// from showing), `quiet` (it shows without its sound) and `volume` (its
/// sound, as a share of how loud it would be), or `block` to keep
/// it from showing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationPending {
    pub room: String,
    /// The message, as the timeline names it.
    #[serde(default)]
    pub message: String,
    /// Its author, by id and by the name the notification shows.
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub author_name: String,
    /// What it says: in an answer, as it should say it, an empty one blank.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    /// It shows the author's avatar; an answer's `false` leaves the picture
    /// out, as a notification about someone unnamed should.
    #[serde(default = "on")]
    pub avatar: bool,
    /// It mentions the account, rather than notifying as any message there
    /// does.
    #[serde(default)]
    pub mention: bool,
    /// It came in a DM or a group DM.
    #[serde(default)]
    pub direct: bool,
    /// Do Not Disturb is on, so Yapfast wouldn't show it.
    #[serde(default)]
    pub dnd: bool,
    /// The account's status on Discord: `online`, `idle`, `dnd` or
    /// `invisible`; empty when Yapfast doesn't know it.
    #[serde(default)]
    pub status: String,
    /// It was sent @silent: Discord's client tells of it without a sound.
    #[serde(default)]
    pub silent: bool,
    /// The author of the message it replies to, by id and by their name
    /// where it was sent; empty when it is no reply, or the original is gone.
    #[serde(default)]
    pub reply_author: String,
    #[serde(default)]
    pub reply_author_name: String,
    /// Whether it shows; a plugin's answer may turn it either way.
    #[serde(default)]
    pub show: bool,
    /// It shows without its sound; a plugin's answer may turn it either way.
    #[serde(default)]
    pub quiet: bool,
    /// How loud its sound plays, in percent of how loud Yapfast's settings
    /// would play it, 0 to 100; none is as loud as they say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<u8>,
    /// In an answer, buttons the notification shows after Yapfast's own Open,
    /// as `notify.send`'s: at most [`NotifySend::BUTTONS`], their words up to
    /// [`NotifySend::LABEL_CHARS`] characters. A press hands the answering
    /// plugin `clicked { from: "notification", id }`, its gesture, and opens
    /// no room; a click on the notification itself still opens its room, as
    /// Yapfast's own does. Drawn where the system draws buttons (Linux);
    /// Windows' toasts keep Open alone.
    ///
    /// [`NotifySend::BUTTONS`]: crate::call::NotifySend::BUTTONS
    /// [`NotifySend::LABEL_CHARS`]: crate::call::NotifySend::LABEL_CHARS
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<crate::call::NotifyButton>,
}

fn on() -> bool {
    true
}

impl NotificationPending {
    /// The longest title a plugin may give, in characters.
    pub const MAX_TITLE: usize = 256;
    /// The longest body, in characters.
    pub const MAX_BODY: usize = 2000;
}

/// A toast (`ui.toast`) or notification (`notify.send`) another plugin posts,
/// before it shows: which plugin, what it says, and how it shows.
///
/// A plugin answers `changed` with the same toast and its own `title`, `text`,
/// `from`, `avatar`, `icon`, `timeout_ms`, `sticky` and `show` (`false` keeps
/// it from showing), or `block` to keep it from showing; `plugin`, `kind`,
/// `room`, `message` and `key` are the poster's and stay as they were.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToastPending {
    /// The plugin posting it, by id.
    pub plugin: String,
    /// `toast` for a `ui.toast` card, `notification` for a `notify.send`
    /// system notification.
    #[serde(default)]
    pub kind: String,
    /// Its bold first line (a toast's `title`, or the person it is about by
    /// name; a notification's title, the plugin's name).
    #[serde(default)]
    pub title: String,
    /// Its words.
    #[serde(default)]
    pub text: String,
    /// A toast's small line under the title: where it came from.
    #[serde(default)]
    pub from: String,
    /// A toast's picture, by address; empty for none.
    #[serde(default)]
    pub avatar: String,
    /// One of Yapfast's icons by name, which leads a toast with no picture.
    #[serde(default)]
    pub icon: String,
    /// The room a click on it opens, and the message there it jumps to; empty
    /// for none.
    #[serde(default)]
    pub room: String,
    #[serde(default)]
    pub message: String,
    /// A toast's own time on screen in milliseconds, none for the person's
    /// choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// A toast that stays until it is closed.
    #[serde(default)]
    pub sticky: bool,
    /// A toast's own name, under which a later one replaces it.
    #[serde(default)]
    pub key: String,
    /// Whether it shows; a plugin's answer may turn it off.
    #[serde(default = "on")]
    pub show: bool,
}

/// A link the person clicked, on its way to the leaving dialog.
///
/// A plugin answers with the same link and an `offer`; the link itself can't
/// change, and the leaving dialog shows whatever is offered beside Visit site,
/// with the plugin's name, so the person still chooses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPending {
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offer: Option<LinkOffer>,
}

/// An app a plugin offers to open a link in: a button's words and the address
/// it opens, whose scheme the manifest's `schemes` must list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkOffer {
    /// The button's words, such as "Open in Spotify": 1 to
    /// [`LinkOffer::MAX_LABEL`] characters on one line.
    pub label: String,
    /// What opens, such as `spotify:track:…`.
    pub uri: String,
}

impl LinkOffer {
    /// The most characters an offer's button says.
    pub const MAX_LABEL: usize = 32;
    /// The longest address an offer opens, in bytes.
    pub const MAX_URI: usize = 2048;
}

/// The quick switcher's search and what it found, in Yapfast's order.
///
/// A plugin answers with `places` in its own order, and may leave some out;
/// a place it adds, or one named twice, makes the whole answer ignored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitcherPending {
    pub query: String,
    pub places: Vec<SwitcherPlace>,
}

/// One place the switcher found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitcherPlace {
    pub id: String,
    pub name: String,
    /// `dm`, `channel`, `voice`, `thread` or `server`.
    pub kind: String,
}

impl SwitcherPending {
    /// The most places a plugin is shown: the first rows of the list, which
    /// are the ones a person reads.
    pub const MAX_PLACES: usize = 50;
    /// The longest search a plugin is shown, in characters.
    pub const MAX_QUERY: usize = 100;

    /// The ids of `answer`'s places, in its order, when it is a reordering of
    /// some of these places and nothing else: none added, none twice.
    pub fn reordered(&self, answer: &SwitcherPending) -> Option<Vec<String>> {
        if answer.query != self.query {
            return None;
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut order = Vec::with_capacity(answer.places.len());
        for place in &answer.places {
            if !self.places.iter().any(|given| given.id == place.id) || !seen.insert(&place.id) {
                return None;
            }
            order.push(place.id.clone());
        }
        Some(order)
    }
}

/// An outgoing message, as a hook may change it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub room: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    #[serde(default)]
    pub attachments: Vec<AttachmentView>,
    /// For a reply: whether it pings the person it replies to, as the
    /// reply bar's switch says; a hook's answer sets it either way (`true`
    /// pings, `false` doesn't). None for a message that replies to nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_ping: Option<bool>,
}

/// A file on its way up, as a hook may rename or strip it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentPending {
    pub room: String,
    pub name: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// The number `uploads.read`, `uploads.write`, `uploads.finish` and
    /// `http.fetch`'s `body_upload` name this file by, while it is held.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub upload: u64,
    /// In an answer: the plugin keeps the file to work on, and says what goes
    /// with `uploads.finish`. The composer goes on without it meanwhile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hold: bool,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// A hook's question to one plugin.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookRequest {
    pub hook: HookKind,
    pub subject: HookSubject,
}

/// What a plugin answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(
    clippy::large_enum_variant,
    reason = "one answer per chain step, made and read once: a boxed subject would cost every reader a dereference for nothing"
)]
pub enum HookOutcome {
    /// It touched nothing, or doesn't handle this hook. The chain moves on.
    Unchanged,
    /// The new subject; the next plugin in the chain sees this one.
    Changed(HookSubject),
    /// Stop the send. Honoured only from a plugin whose manifest says
    /// `"on_failure": "block"`, which needs `messages.intercept`; from any
    /// other it is the fail-open answer and the message goes as it was.
    Block { reason: String },
}

/// A typing indicator about to be sent.
///
/// There is nothing in it to change: a plugin either lets it go or withholds
/// it, which is what `typing.intercept` is for. The room is there so a plugin
/// can tell one conversation from another.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypingPending {
    pub room: String,
}

impl HookOutcome {
    /// The subject to carry forward, if this answer changed it.
    pub fn subject(&self) -> Option<&HookSubject> {
        match self {
            HookOutcome::Changed(subject) => Some(subject),
            HookOutcome::Unchanged | HookOutcome::Block { .. } => None,
        }
    }

    /// Whether this answer stops the send.
    pub fn blocks(&self) -> bool {
        matches!(self, HookOutcome::Block { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hook_has_a_budget_inside_its_chain() {
        for hook in HookKind::ALL {
            let budget = hook.budget();
            assert!(budget.per_plugin_ms > 0);
            if let Some(chain) = budget.chain_ms {
                assert!(budget.per_plugin_ms <= chain);
            }
        }
    }

    #[test]
    fn the_two_message_hooks_share_one_budget() {
        assert_eq!(
            HookKind::MessagePreSend.budget().chain_ms,
            Some(100),
            "a whole send may wait 100 ms, and no more"
        );
        assert_eq!(
            HookKind::MessagePreEdit.budget(),
            HookKind::MessagePreSend.budget()
        );
    }

    #[test]
    fn a_ranking_keeps_to_the_places_it_was_given() {
        let place = |id: &str| SwitcherPlace {
            id: id.into(),
            name: id.into(),
            kind: "channel".into(),
        };
        let given = SwitcherPending {
            query: "ge".into(),
            places: vec![place("a"), place("b"), place("c")],
        };
        let answer = |ids: &[&str]| SwitcherPending {
            query: "ge".into(),
            places: ids.iter().map(|id| place(id)).collect(),
        };
        assert_eq!(
            given.reordered(&answer(&["c", "a"])),
            Some(vec!["c".to_owned(), "a".to_owned()]),
            "reordered, and b left out"
        );
        assert_eq!(given.reordered(&answer(&["a", "z"])), None, "z was added");
        assert_eq!(given.reordered(&answer(&["a", "a"])), None, "a twice");
        let mut other = answer(&["a"]);
        other.query = "x".into();
        assert_eq!(given.reordered(&other), None, "about another search");
    }

    #[test]
    fn a_draft_survives_a_round_trip() {
        let request = HookRequest {
            hook: HookKind::MessagePreSend,
            subject: HookSubject::Draft(Draft {
                room: "room-1".into(),
                body: "hello".into(),
                reply_to: None,
                attachments: Vec::new(),
                reply_ping: None,
            }),
        };
        let text = serde_json::to_string(&request).unwrap();
        assert_eq!(serde_json::from_str::<HookRequest>(&text).unwrap(), request);
    }
}
