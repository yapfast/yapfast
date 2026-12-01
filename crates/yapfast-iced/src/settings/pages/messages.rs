//! Messages: how messages show, the clock and the date.

use iced::{Element, widget::text};

use super::{Pref, message_size, pref};
use crate::settings::Page;
use crate::{
    app::Message,
    controls::choices,
    form::{self, switch},
    i18n::{tr, tr_mark},
};

pub(super) const DATE_FORMATS: [&str; 3] = [
    tr_mark!("Day/Month/Year"),
    tr_mark!("Month/Day/Year"),
    tr_mark!("Year-Month-Day"),
];

impl<'a> Page<'a> {
    pub(in crate::settings) fn messages_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.prefs;
        let twelve = prefs.twelve_hour_clock();
        let preview = self.sample(vec![
            text(tr!(
                self.cx.i18n,
                "Thinking co-op after nine, if people are up for it."
            ))
            .size(message_size(prefs))
            .color(theme.text)
            .into(),
        ]);
        let date = prefs
            .date_format
            .and_then(|index| usize::try_from(index).ok())
            .unwrap_or(usize::from(twelve));
        let typing_description = if cfg!(feature = "matrix") && self.linked() {
            tr!(
                self.cx.i18n,
                "Discord and Matrix show \"typing...\" while you write. Others still show here when they type."
            )
        } else if cfg!(feature = "matrix") {
            tr!(
                self.cx.i18n,
                "Matrix shows \"typing...\" while you write. Others still show here when they type."
            )
        } else {
            tr!(
                self.cx.i18n,
                "Discord shows \"typing...\" while you write. Others still show here when they type."
            )
        };
        form::page([
            form::title(theme, tr!(self.cx.i18n, "Messages")),
            preview,
            form::group([
                form::heading(theme, tr!(self.cx.i18n, "CLOCK")),
                switch(
                    tr!(self.cx.i18n, "Show seconds"),
                    prefs.clock_seconds,
                    Some(pref(Pref::Seconds(!prefs.clock_seconds))),
                )
                .description(tr!(self.cx.i18n, "Message times show them, as 21:41:05."))
                .view(self.cx.look),
                form::heading(theme, tr!(self.cx.i18n, "DATE FORMAT")),
                choices(theme, &DATE_FORMATS.map(|source| self.cx.i18n.text(source)), date, |index| {
                    pref(Pref::DateFormat(index))
                }),
            ]),
            form::rule(theme),
            self.flip(
                tr!(self.cx.i18n, "Show link previews"),
                tr!(self.cx.i18n, "Cards for links, videos and bots under messages. Linked pictures still show."),
                prefs.link_previews.unwrap_or(true),
                Pref::LinkPreviews,
            ),
            self.flip(
                tr!(self.cx.i18n, "Collapse long messages"),
                tr!(self.cx.i18n, "Long messages and code show their first lines, with Show more to see the rest."),
                self.cx.layout.collapse_long,
                Pref::CollapseLong,
            ),
            self.flip(
                tr!(self.cx.i18n, "Show boost gems"),
                tr!(self.cx.i18n, "A gem by the name of each member boosting their Discord server, in the member list."),
                prefs.boost_gems.unwrap_or(true),
                Pref::BoostGems,
            ),
            switch(
                tr!(self.cx.i18n, "Let others see when you're typing"),
                prefs.share_typing.unwrap_or(true),
                Some(pref(Pref::ShareTyping(!prefs.share_typing.unwrap_or(true)))),
            )
            .description(typing_description)
            .view(self.cx.look),
            self.flip(
                tr!(self.cx.i18n, "Mention people you reply to"),
                tr!(self.cx.i18n, "They get notified of your reply. Switch it for one reply with @ On on the reply bar."),
                prefs.reply_ping.unwrap_or(true),
                Pref::ReplyPing,
            ),
            self.flip(
                tr!(self.cx.i18n, "Remove tracking from links you send"),
                tr!(self.cx.i18n, "Takes out tags like utm_source and fbclid, and share ids from YouTube, Spotify and X. The links still go to the same page."),
                prefs.strip_tracking.unwrap_or(true),
                Pref::StripTracking,
            ),
            self.flip(
                tr!(self.cx.i18n, "Peek at channels"),
                tr!(self.cx.i18n, "Hold Alt over a channel or DM in the list to see its newest messages without opening it or marking it read."),
                self.cx.layout.peek_channels,
                Pref::PeekChannels,
            ),
            self.flip(
                tr!(self.cx.i18n, "Number keys for quick reactions"),
                tr!(self.cx.i18n, "With a message's menu open, 1 to 4 add the four reactions at its top, each numbered in its corner."),
                self.cx.layout.reaction_digits,
                Pref::ReactionDigits,
            ),
            self.flip(
                tr!(self.cx.i18n, "Search DMs with the quick switcher"),
                tr!(self.cx.i18n, "The box at the top of the DM list opens the quick switcher, as Discord's \"Find or start a conversation\" does, instead of filtering the list."),
                self.cx.layout.dm_search_switcher,
                Pref::DmSearchSwitcher,
            ),
        ])
    }
}
