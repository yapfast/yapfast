//! Window: the application's icon and the tray's, the title bar, the
//! see-through window, and how Yapfast starts and closes.

use iced::Element;
use yapfast_core::i18n::tr;

use super::{Pref, pref};
use crate::settings::{Card, Key, Page};
use crate::{app::Message, desktop::Autostart, form};

impl<'a> Page<'a> {
    pub(in crate::settings) fn window_page(self) -> Element<'a, Message> {
        form::sections(
            self.desktop_icons_card()
                .into_iter()
                .chain(self.title_bar_card())
                .chain(self.see_through_card())
                .chain(self.startup_card()),
        )
    }

    /// Starting with the computer (Discord's two startup switches, where
    /// the desktop has a startup entry), closing to the tray, and a
    /// second Yapfast.
    fn startup_card(self) -> Option<Element<'a, Message>> {
        let look = self.cx.look;
        let prefs = &self.cx.layout.prefs;
        let mut card = self.card(Card::Startup);
        if let Some(start) = self.s.platform.autostart {
            // Discord's OS_OPEN_ON_STARTUP and OS_START_MINIMIZED: the
            // second greyed out and shown off while the first is off.
            let open = start != Autostart::Off;
            let minimized = start == Autostart::Tray;
            card = card
                .push(
                    self.switch(
                        Key::OpenOnStartup,
                        open,
                        Some(pref(Pref::OpenOnStartup(!open))),
                    )
                    .view(look),
                )
                .push(
                    self.switch(
                        Key::StartMinimized,
                        minimized,
                        open.then(|| pref(Pref::StartMinimized(!minimized))),
                    )
                    .off((!open).then_some(tr("Yapfast doesn't open when your computer starts.")))
                    .view(look),
                );
        }
        let close = prefs.close_to_tray.unwrap_or(true);
        let mut tray = self.switch(
            Key::CloseToTray,
            close,
            Some(pref(Pref::CloseToTray(!close))),
        );
        if !self.cx.tray {
            tray = tray.hint(tr(
                "No system tray is running, so closing the window quits Yapfast.",
            ));
        }
        card.push(tray.view(look))
            .push(self.flip(
                Key::MultipleWindows,
                prefs.multiple_windows,
                Pref::MultipleWindows,
            ))
            .view(look)
    }
}
