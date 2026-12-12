//! Advanced: the GPU for drawing, the network for blocked places (folded
//! until opened), Developer Mode, Discord links, and the log.

use iced::{
    Element,
    widget::{column, scrollable, text},
};
use yapfast_core::logging::LogLevel;

use super::{Pref, pref};
use crate::settings::{Card, Drop, Event, Key, Page};
use crate::{
    app::Message,
    controls::{Kind, action, slider},
    form,
    pictures::Icon,
};
use yapfast_core::i18n::tr;

impl<'a> Page<'a> {
    pub(in crate::settings) fn advanced_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let prefs = &self.cx.layout.prefs;
        let mut render = self.switch(
            Key::GpuRendering,
            prefs.gpu_rendering,
            Some(pref(Pref::GpuRendering(!prefs.gpu_rendering))),
        );
        if let Some(restart) = self.restart_row() {
            render = render.below(restart);
        }
        let performance = self.card(Card::Performance).push(render.view(look));
        form::sections(
            performance
                .view(look)
                .into_iter()
                .chain(self.network_card())
                .chain(self.developer_card())
                .chain(self.log_card()),
        )
    }

    /// Developer Mode, Discord's links where the desktop can hand them
    /// over, and how much the log takes.
    fn developer_card(self) -> Option<Element<'a, Message>> {
        const LEVELS: [LogLevel; 3] = [LogLevel::Info, LogLevel::Error, LogLevel::Off];
        let look = self.cx.look;
        let mut card = self.card(Card::Developer).push(self.flip(
            Key::DeveloperMode,
            self.cx.layout.developer_mode,
            Pref::DeveloperMode,
        ));
        if let Some(links) = self.s.platform.discord_links {
            card = card.push(self.flip(Key::DiscordLinks, links, Pref::DiscordLinks));
        }
        let level = self
            .cx
            .layout
            .prefs
            .log_level
            .unwrap_or_else(yapfast_core::logging::desktop_level);
        let current = LEVELS.iter().position(|choice| *choice == level);
        card.push(
            self.row(Key::LogLevel)
                .end(
                    form::dropdown(
                        LEVELS
                            .iter()
                            .map(|choice| choice.label().to_owned())
                            .collect(),
                        current,
                        self.s.open == Some(Drop::LogLevel),
                        crate::app::settings(Event::Drop(Drop::LogLevel)),
                        |index| pref(Pref::LogLevel(LEVELS[index])),
                    )
                    .width(crate::settings::END)
                    .view(look),
                )
                .view(look),
        )
        .view(look)
    }

    /// The log, with Copy and Clear at its title's end.
    fn log_card(self) -> Option<Element<'a, Message>> {
        let look = self.cx.look;
        let theme = look.theme;
        let logs = self.s.logs.as_ref()?;
        let buttons = form::buttons([
            action(
                theme,
                tr("Copy"),
                Kind::Plain,
                matches!(logs, Ok(logs) if !logs.is_empty())
                    .then(|| crate::app::settings(Event::CopyLogs)),
            )
            .small()
            .into(),
            action(
                theme,
                tr("Clear"),
                Kind::Danger,
                (!matches!(logs, Ok(logs) if logs.is_empty()))
                    .then(|| crate::app::settings(Event::ClearLogs)),
            )
            .small()
            .into(),
        ]);
        let body: Element<'a, Message> = match logs {
            Ok(logs) if logs.is_empty() => form::note(theme, tr("The log is empty.")),
            Ok(logs) => scrollable(column(logs.lines().map(|line| {
                let mut fields = line.split_ascii_whitespace();
                let level = fields
                    .next()
                    .filter(|time| time.contains('T') && time.ends_with('Z'))
                    .and_then(|_| fields.next());
                let ink = match level {
                    Some("ERROR") => theme.danger_text,
                    Some("WARN") => theme.loud,
                    Some("INFO") => theme.accent,
                    Some("DEBUG" | "TRACE") => theme.muted,
                    _ => theme.text,
                };
                text(line)
                    .size(12)
                    .font(iced::Font::MONOSPACE)
                    .color(ink)
                    .wrapping(iced::widget::text::Wrapping::Glyph)
                    .into()
            })))
            .height(240)
            .into(),
            Err(error) => form::error(theme, error.as_str()).into(),
        };
        form::section(tr("Log"))
            .action(Some(buttons))
            .push(form::padded(body))
            .view(look)
    }

    /// Network: for places where Discord is blocked or slowed. Packets
    /// sent before a call connects, as Discord Drover sends them, and a
    /// proxy for Discord's connections; the card says first that it's off
    /// Discord's own path, and stays folded until opened.
    fn network_card(self) -> Option<Element<'a, Message>> {
        use super::Net;
        use yapfast_core::yapfast_discord::net::MOST_DELAY;
        let look = self.cx.look;
        let theme = look.theme;
        let card = self.card(Card::Network);
        if !self.unfolded(Card::Network) {
            return card.view(look);
        }
        let network = &self.cx.layout.network;
        let net = |change: Net| pref(Pref::Network(change));
        let mut prime = self.switch(
            Key::VoicePrime,
            network.voice_prime,
            Some(net(Net::Prime(!network.voice_prime))),
        );
        if network.voice_prime {
            let most = MOST_DELAY.as_millis() as u32;
            let mut fields = column![
                text("Packets, in hex, set apart by commas")
                    .size(14)
                    .color(theme.text),
                form::field(
                    theme,
                    "settings-network-packets",
                    yapfast_core::yapfast_discord::net::DROVER_PACKETS,
                    network.packets_text(),
                )
                .on_input(move |text| net(Net::Packets(text))),
                text("A packet of your own, in hex, sent first (optional)")
                    .size(14)
                    .color(theme.text),
                form::field(
                    theme,
                    "settings-network-extra",
                    "Empty: none",
                    &network.prime_extra,
                )
                .on_input(move |text| net(Net::Extra(text))),
                slider(
                    "Wait before connecting",
                    network.delay_ms(),
                    most,
                    move |ms| net(Net::Delay(ms)),
                )
                .step(10)
                // Milliseconds: no 100% to mark or snap to.
                .mark(false)
                .shown(format!("{} ms", network.delay_ms()))
                .view(theme),
            ]
            .spacing(8);
            if let Err(error) = network.prime() {
                fields = fields.push(form::error(theme, error));
            }
            prime = prime.below(fields);
        }
        let mut proxy = column![
            form::field(
                theme,
                "settings-network-proxy",
                "socks5h://127.0.0.1:1080 or http://user:password@host:8080",
                &network.proxy,
            )
            .on_input(move |text| net(Net::Proxy(text))),
        ]
        .spacing(8);
        match network.proxy() {
            Err(error) => proxy = proxy.push(form::error(theme, error)),
            Ok(wanted) => {
                if wanted != yapfast_core::yapfast_discord::net::proxy() {
                    let ink = crate::theme::rgb(theme.text);
                    let restart = action(
                        theme,
                        tr("Restart Yapfast"),
                        Kind::Plain,
                        Some(crate::app::settings(Event::Restart)),
                    )
                    .icon(look.icon(Icon::Refresh, 18, ink));
                    proxy = proxy.push(form::beside(
                        text(
                            "The proxy changes when Yapfast restarts. Restarting leaves any call.",
                        )
                        .size(14)
                        .color(theme.text),
                        restart,
                    ));
                }
            }
        }
        card.push(form::padded(form::note(
            theme,
            "For places where Discord or its calls are blocked. These change how Yapfast talks to Discord in ways Discord's own app doesn't, so leave them off unless you need them.",
        )))
        .push(prime.view(look))
        .push(self.row(Key::Proxy).below(proxy).view(look))
        .view(look)
    }

    /// While the GPU setting differs from what draws now: when it takes
    /// effect, and Restart Yapfast. The renderer is chosen once as Yapfast
    /// starts (`graphics::plan`).
    fn restart_row(self) -> Option<Element<'a, Message>> {
        let gpu = self.cx.layout.prefs.gpu_rendering;
        if gpu == crate::renderer::gpu() {
            return None;
        }
        let theme = self.cx.look.theme;
        let words = if gpu {
            tr("Yapfast switches to the GPU when it restarts. Restarting leaves any call.")
        } else {
            tr("Yapfast switches to the processor when it restarts. Restarting leaves any call.")
        };
        let ink = crate::theme::rgb(theme.text);
        let restart = action(
            theme,
            tr("Restart Yapfast"),
            Kind::Plain,
            Some(crate::app::settings(Event::Restart)),
        )
        .icon(self.cx.look.icon(Icon::Refresh, 18, ink));
        Some(form::beside(
            text(words).size(14).color(theme.text),
            restart,
        ))
    }
}
