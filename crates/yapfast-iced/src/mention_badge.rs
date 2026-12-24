//! Server and channel badges use the theme's `mention-*` colours.
//! Choose the colours at draw time so toggling the setting preserves
//! the kinds of mentions already counted.

use crate::controls::{Count, count_badge, count_pill_in};
use iced::{Color, Element};
use yapfast_core::mention::{MentionKind, MentionKinds};

use crate::ctx::Ctx;

/// The ground and ink of a badge counting mentions of `kind`. A direct one
/// is the theme's red, as the badge always was.
pub fn colours(cx: &Ctx<'_>, kind: MentionKind) -> (Color, Color) {
    let theme = cx.look.theme;
    if !cx.layout.prefs.mention_colours.unwrap_or(true) {
        return (theme.danger, theme.on_danger);
    }
    match kind {
        MentionKind::Direct => (theme.mention_direct, theme.on_danger),
        MentionKind::Role => (theme.mention_role, theme.on_mention),
        MentionKind::Everyone => (theme.mention_everyone, theme.on_mention),
        MentionKind::Low => (theme.mention_low, theme.on_mention),
    }
}

/// What a badge says for mentions of these kinds: their total, and the
/// kind that gives it its colour, the most important there; direct for none.
pub fn badge_for(kinds: MentionKinds) -> (String, MentionKind) {
    (count_badge(kinds.total()), kinds.top().unwrap_or_default())
}

/// [`yapfast_iced_kit::controls::count_pill`] in the colour of `kind`.
pub fn pill<'a, M: Clone + 'a>(
    cx: &Ctx<'_>,
    count: &str,
    kind: MentionKind,
    look: Count,
    ring: Option<Color>,
) -> Element<'a, M> {
    let (ground, ink) = colours(cx, kind);
    count_pill_in(cx.look.theme, count, look, ring, ground, ink)
}
