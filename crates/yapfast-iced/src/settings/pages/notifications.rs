//! Notifications: desktop notifications, what they show, and on Windows
//! the taskbar's flash.

use iced::Element;

use super::{Pref, pref};
use crate::settings::{Card, Key, Page};
use crate::{app::Message, form};
use yapfast_core::i18n::{self, tr};

impl<'a> Page<'a> {
    pub(in crate::settings) fn notifications_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let prefs = &self.cx.layout.prefs;
        let on = prefs.notifications.unwrap_or(true);
        let rules = if cfg!(feature = "matrix") && self.linked() {
            tr(
                "Each Discord server's notification settings and your Matrix notification rules decide",
            )
        } else if cfg!(feature = "matrix") {
            tr("Your Matrix notification rules decide")
        } else {
            tr("Each Discord server's notification settings decide")
        };
        let words = prefs.notification_text.unwrap_or(true);
        let more = crate::app::settings(crate::settings::Event::More(Key::Notifications));
        let mut card = self
            .card(Card::Notifications)
            .push(
                self.row(Key::Notifications)
                    .more(
                        i18n::fill(
                            tr("{} which messages notify: usually DMs and mentions."),
                            &[&rules],
                        ),
                        self.s.more == Some(Key::Notifications),
                        more,
                    )
                    .switch(look.theme, on, Some(pref(Pref::Notifications(!on))))
                    .view(look),
            )
            .push(
                self.switch(
                    Key::NotificationText,
                    words,
                    on.then(|| pref(Pref::NotificationText(!words))),
                )
                .off((!on).then_some(tr("Desktop notifications are off.")))
                .view(look),
            );
        // Only on Windows, as Discord's client offers it: on Linux an
        // attention request can bring the window forward or switch the
        // desktop to it, which a message mustn't.
        if cfg!(windows) {
            card = card.push(self.flip(
                Key::FlashTaskbar,
                prefs.flash_taskbar.unwrap_or(true),
                Pref::FlashTaskbar,
            ));
        }
        form::sections(card.view(look))
    }
}
