//! Messages: how messages show, what sending one tells others, and the
//! shortcuts around them.

use iced::{Element, widget::text};

use super::{Pref, message_size};
use crate::settings::{Card, Key, Page};
use crate::{app::Message, form};
use yapfast_core::i18n::{self, tr};

impl<'a> Page<'a> {
    pub(in crate::settings) fn messages_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let layout = self.cx.layout;
        let prefs = &layout.prefs;
        let preview = self.sample(vec![
            text(tr("Thinking co-op after nine, if people are up for it."))
                .size(message_size(prefs))
                .color(theme.text)
                .into(),
        ]);
        let networks = if cfg!(feature = "matrix") && self.linked() {
            tr("Discord and Matrix show")
        } else if cfg!(feature = "matrix") {
            tr("Matrix shows")
        } else {
            tr("Discord shows")
        };
        let typing = self
            .row(Key::ShareTyping)
            .hint(i18n::fill(
                tr("{} \"typing...\" while you write. Others still show here when they type."),
                &[&networks],
            ))
            .switch(
                theme,
                prefs.share_typing.unwrap_or(true),
                Some(super::pref(Pref::ShareTyping(
                    !prefs.share_typing.unwrap_or(true),
                ))),
            )
            .view(look);
        // Discord's Show user avatars: Compact's alone, so in Default it
        // shows on and can't change, and says where Compact is.
        let compact = prefs.message_display_compact;
        let avatars = self
            .row(Key::CompactAvatars)
            .off((!compact).then_some(
                tr("To hide avatars, go to Accessibility and select Compact under Chat Message Display."),
            ))
            .switch(
                theme,
                !compact || prefs.display_compact_avatars,
                compact.then(|| super::pref(Pref::CompactAvatars(!prefs.display_compact_avatars))),
            )
            .view(look);
        let display = self
            .card(Card::MessageDisplay)
            .push(self.flip(
                Key::LinkPreviews,
                prefs.link_previews.unwrap_or(true),
                Pref::LinkPreviews,
            ))
            .push(avatars)
            .push(self.flip(Key::CollapseLong, layout.collapse_long, Pref::CollapseLong))
            .push(self.flip(
                Key::BoostGems,
                prefs.boost_gems.unwrap_or(true),
                Pref::BoostGems,
            ));
        let sending = self
            .card(Card::MessageSending)
            .push(typing)
            .push(self.flip(
                Key::ReplyPing,
                prefs.reply_ping.unwrap_or(true),
                Pref::ReplyPing,
            ))
            .push(self.flip(
                Key::StripTracking,
                prefs.strip_tracking.unwrap_or(true),
                Pref::StripTracking,
            ))
            .push(self.flip(
                Key::SplitLongMessages,
                prefs.split_long_messages,
                Pref::SplitLongMessages,
            ));
        let shortcuts = self
            .card(Card::MessageShortcuts)
            .push(self.flip(Key::PeekChannels, layout.peek_channels, Pref::PeekChannels))
            .push(self.flip(
                Key::ReactionDigits,
                layout.reaction_digits,
                Pref::ReactionDigits,
            ))
            .push(self.flip(
                Key::DmSearchSwitcher,
                layout.dm_search_switcher,
                Pref::DmSearchSwitcher,
            ));
        form::sections(
            std::iter::once(preview)
                .chain(display.view(look))
                .chain(sending.view(look))
                .chain(shortcuts.view(look)),
        )
    }
}
