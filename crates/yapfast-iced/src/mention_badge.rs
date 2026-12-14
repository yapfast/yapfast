//! The badge that counts mentions, in the colour of the kind of ping it
//! counts, as Discord is testing it: red for this account by name, blurple
//! for @everyone, teal for a role, grey for a ping of low importance. The
//! colours are the theme's `mention-*` tokens.

use crate::controls::{Count, count_badge, count_pill_in};
use iced::{Color, Element};
use yapfast_core::mention::{MentionKind, MentionKinds};

use crate::theme::Theme;

/// The ground and ink of a badge counting mentions of `kind`. A direct one
/// is the theme's red, as the badge always was.
pub fn colours(theme: &Theme, kind: MentionKind) -> (Color, Color) {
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
    theme: &Theme,
    count: &str,
    kind: MentionKind,
    look: Count,
    ring: Option<Color>,
) -> Element<'a, M> {
    let (ground, ink) = colours(theme, kind);
    count_pill_in(theme, count, look, ring, ground, ink)
}
