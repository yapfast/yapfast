//! Messages: how messages show.

use iced::{Element, widget::text};

use super::{Pref, message_size, pref};
use crate::settings::Page;
use crate::{
    app::Message,
    form::{self, switch},
};

impl<'a> Page<'a> {
    pub(in crate::settings) fn messages_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.prefs;
        let preview = self.sample(vec![
            text("Thinking co-op after nine, if people are up for it.")
                .size(message_size(prefs))
                .color(theme.text)
                .into(),
        ]);
        let networks = if cfg!(feature = "matrix") && self.linked() {
            "Discord and Matrix show"
        } else if cfg!(feature = "matrix") {
            "Matrix shows"
        } else {
            "Discord shows"
        };
        form::page([
            form::title(theme, "Messages"),
            preview,
            self.flip(
                "Show link previews",
                "Cards for links, videos and bots under messages. Linked pictures still show.",
                prefs.link_previews.unwrap_or(true),
                Pref::LinkPreviews,
            ),
            self.flip(
                "Render message formatting",
                "Show Markdown and HTML formatting in sent messages. Turn off to see the source.",
                prefs.message_markup.unwrap_or(true),
                Pref::MessageMarkup,
            ),
            self.flip(
                "Collapse long messages",
                "Long messages and code show their first lines, with Show more to see the rest.",
                self.cx.layout.collapse_long,
                Pref::CollapseLong,
            ),
            self.flip(
                "Show boost gems",
                "A gem by the name of each member boosting their Discord server, in the member list.",
                prefs.boost_gems.unwrap_or(true),
                Pref::BoostGems,
            ),
            switch(
                "Let others see when you're typing",
                prefs.share_typing.unwrap_or(true),
                Some(pref(Pref::ShareTyping(!prefs.share_typing.unwrap_or(true)))),
            )
            .description(format!(
                "{networks} \"typing...\" while you write. Others still show here when they type."
            ))
            .view(self.cx.look),
            self.flip(
                "Mention people you reply to",
                "They get notified of your reply. Switch it for one reply with @ On on the reply bar.",
                prefs.reply_ping.unwrap_or(true),
                Pref::ReplyPing,
            ),
            self.flip(
                "Remove tracking from links you send",
                "Takes out tags like utm_source and fbclid, and share ids from YouTube, Spotify and X. The links still go to the same page.",
                prefs.strip_tracking.unwrap_or(true),
                Pref::StripTracking,
            ),
            self.flip(
                "Peek at channels",
                "Hold Alt over a channel or DM in the list to see its newest messages without opening it or marking it read.",
                self.cx.layout.peek_channels,
                Pref::PeekChannels,
            ),
            self.flip(
                "Number keys for quick reactions",
                "With a message's menu open, 1 to 4 add the four reactions at its top, each numbered in its corner.",
                self.cx.layout.reaction_digits,
                Pref::ReactionDigits,
            ),
            self.flip(
                "Search DMs with the quick switcher",
                "The box at the top of the DM list opens the quick switcher, as Discord's \"Find or start a conversation\" does, instead of filtering the list.",
                self.cx.layout.dm_search_switcher,
                Pref::DmSearchSwitcher,
            ),
        ])
    }
}
