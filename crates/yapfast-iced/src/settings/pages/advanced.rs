//! Advanced: starting at sign-in, Discord links, the tray, more windows,
//! the GPU for drawing and for streams, the network for blocked places,
//! and Developer Mode.

use iced::{
    Element,
    widget::{column, text},
};

use super::{Pref, pref};
use crate::settings::{Event, Page};
use crate::{
    app::Message,
    controls::{Kind, action, slider},
    desktop::Autostart,
    form::{self, switch},
    i18n::tr,
    pictures::Icon,
};

impl<'a> Page<'a> {
    pub(in crate::settings) fn advanced_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.prefs;
        let mut parts = vec![form::title(theme, tr!(self.cx.i18n, "Advanced"))];
        let platform = self.s.platform;
        if let Some(start) = platform.autostart {
            // Discord's OS_OPEN_ON_STARTUP and OS_START_MINIMIZED: the second
            // greyed out and shown off while the first is off.
            let open = start != Autostart::Off;
            let minimized = start == Autostart::Tray;
            parts.push(
                switch(
                    tr!(
                        self.cx.i18n,
                        "Automatically open Yapfast when your computer starts up"
                    ),
                    open,
                    Some(pref(Pref::OpenOnStartup(!open))),
                )
                .view(self.cx.look),
            );
            parts.push(
                switch(
                    tr!(self.cx.i18n, "Start Yapfast minimized"),
                    minimized,
                    open.then(|| pref(Pref::StartMinimized(!minimized))),
                )
                .description(tr!(
                    self.cx.i18n,
                    "Start Yapfast in the background, out of your way."
                ))
                .view(self.cx.look),
            );
        }
        if let Some(links) = platform.discord_links {
            parts.push(self.flip(
                tr!(self.cx.i18n, "Open Discord links in Yapfast"),
                tr!(self.cx.i18n, "discord:// links from other apps and shortcuts open here instead of Discord. Turning it off gives them back to the app that had them."),
                links,
                Pref::DiscordLinks,
            ));
        }
        let tray = self.cx.tray;
        parts.extend([
            self.flip(
                tr!(self.cx.i18n, "Close to tray"),
                if tray {
                    tr!(self.cx.i18n, "Closing the window keeps Yapfast running in the system tray, with any call. Quit from the tray icon's menu.")
                } else {
                    tr!(self.cx.i18n, "No system tray is running, so closing the window quits Yapfast.")
                },
                prefs.close_to_tray.unwrap_or(true),
                Pref::CloseToTray,
            ),
            self.flip(
                tr!(self.cx.i18n, "Allow multiple windows"),
                tr!(self.cx.i18n, "Starting Yapfast while it runs opens another Yapfast, with its own window and tray icon. Off, it brings the open window forward."),
                prefs.multiple_windows,
                Pref::MultipleWindows,
            ),
            self.flip(
                tr!(self.cx.i18n, "Render with the GPU"),
                tr!(self.cx.i18n, "Hardware acceleration. Off, Yapfast draws on the processor, which uses about half the memory."),
                prefs.gpu_rendering,
                Pref::GpuRendering,
            ),
        ]);
        parts.extend(self.restart_row());
        parts.extend([
            self.flip(
                tr!(self.cx.i18n, "Encode streams with the GPU"),
                tr!(self.cx.i18n, "Screen sharing uses the graphics card's video encoder, which takes almost no processor time and looks better at low bitrates. Off, or without one, Yapfast encodes on the processor."),
                self.cx.layout.voice.gpu_encoding.unwrap_or(true),
                Pref::GpuEncoding,
            ),
            self.flip(
                crate::i18n::tr!(self.cx.i18n, "Enhanced live preview quality"),
                crate::i18n::tr!(self.cx.i18n, "Show your own preview at the stream's resolution and frame rate. Uses more resources and applies to the next stream."),
                self.cx.layout.voice.enhanced_live_preview,
                Pref::EnhancedLivePreview,
            ),
            self.network_section(),
            self.flip(
                tr!(self.cx.i18n, "Developer Mode"),
                tr!(self.cx.i18n, "Menus offer Copy ID for servers, channels and people, which helps when you write apps that use the Discord API."),
                self.cx.layout.developer_mode,
                Pref::DeveloperMode,
            ),
            text(tr!(self.cx.i18n, "Icons from Solar by 480 Design (CC BY 4.0), many of them adapted, and from Lucide (ISC)."))
                .size(12)
                .color(theme.faint)
                .into(),
        ]);
        form::page(parts)
    }

    /// NETWORK: for places where Discord is blocked or slowed. Packets sent
    /// before a call connects, as Discord Drover sends them, and a proxy
    /// for Discord's connections; each says it's off Discord's own path.
    fn network_section(self) -> Element<'a, Message> {
        use super::Net;
        use yapfast_core::yapfast_discord::net::MOST_DELAY;
        let theme = self.cx.look.theme;
        let network = &self.cx.layout.network;
        let net = |change: Net| pref(Pref::Network(change));
        let mut parts = vec![
            form::heading(theme, "NETWORK"),
            form::note(
                theme,
                "For places where Discord or its calls are blocked. These change how Yapfast talks to Discord in ways Discord's own app doesn't, so leave them off unless you need them.",
            ),
            switch(
                "Send packets before joining a call",
                network.voice_prime,
                Some(net(Net::Prime(!network.voice_prime))),
            )
            .description(
                "Before a call connects, sends a few small packets to the voice server, then waits, as Discord Drover does. Some networks that block calls let them through then. Joining a call takes the wait longer.",
            )
            .view(self.cx.look),
        ];
        if network.voice_prime {
            parts.push(
                column![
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
                ]
                .spacing(8)
                .into(),
            );
            let most = MOST_DELAY.as_millis() as u32;
            parts.push(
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
            );
            if let Err(error) = network.prime() {
                parts.push(form::error(theme, error).into());
            }
        }
        parts.push(
            column![
                text("Proxy").size(14).color(theme.text),
                form::field(
                    theme,
                    "settings-network-proxy",
                    "socks5h://127.0.0.1:1080 or http://user:password@host:8080",
                    &network.proxy,
                )
                .on_input(move |text| net(Net::Proxy(text))),
            ]
            .spacing(8)
            .into(),
        );
        match network.proxy() {
            Err(error) => parts.push(form::error(theme, error).into()),
            Ok(wanted) => {
                parts.push(form::note(
                    theme,
                    "Discord's messages, pictures, its captchas and the connections calls start with go through it; a call's sound and video don't. Use only a proxy you trust. socks5h:// lets the proxy look up Discord's addresses, where your network's lookups are blocked.",
                ));
                if wanted != yapfast_core::yapfast_discord::net::proxy() {
                    let ink = crate::theme::rgb(theme.text);
                    let restart = action(
                        theme,
                        "Restart Yapfast",
                        Kind::Plain,
                        Some(crate::app::settings(Event::Restart)),
                    )
                    .icon(self.cx.look.icon(Icon::Refresh, 18, ink));
                    parts.push(form::beside(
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
        form::group(parts)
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
            tr!(
                self.cx.i18n,
                "Yapfast switches to the GPU when it restarts. Restarting leaves any call."
            )
        } else {
            tr!(
                self.cx.i18n,
                "Yapfast switches to the processor when it restarts. Restarting leaves any call."
            )
        };
        let ink = crate::theme::rgb(theme.text);
        let restart = action(
            theme,
            tr!(self.cx.i18n, "Restart Yapfast"),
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
