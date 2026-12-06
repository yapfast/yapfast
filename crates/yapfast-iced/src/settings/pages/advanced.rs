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
    controls::{Kind, action},
    desktop::Autostart,
    form::{self, switch},
    pictures::Icon,
};

impl<'a> Page<'a> {
    pub(in crate::settings) fn advanced_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let prefs = &self.cx.layout.prefs;
        let mut parts = vec![form::title(theme, "Advanced")];
        let platform = self.s.platform;
        if let Some(start) = platform.autostart {
            // Discord's OS_OPEN_ON_STARTUP and OS_START_MINIMIZED: the second
            // greyed out and shown off while the first is off.
            let open = start != Autostart::Off;
            let minimized = start == Autostart::Tray;
            parts.push(
                switch(
                    "Automatically open Yapfast when your computer starts up",
                    open,
                    Some(pref(Pref::OpenOnStartup(!open))),
                )
                .view(self.cx.look),
            );
            parts.push(
                switch(
                    "Start Yapfast minimized",
                    minimized,
                    open.then(|| pref(Pref::StartMinimized(!minimized))),
                )
                .description("Start Yapfast in the background, out of your way.")
                .view(self.cx.look),
            );
        }
        if let Some(links) = platform.discord_links {
            parts.push(self.flip(
                "Open Discord links in Yapfast",
                "discord:// links from other apps and shortcuts open here instead of Discord. Turning it off gives them back to the app that had them.",
                links,
                Pref::DiscordLinks,
            ));
        }
        let tray = self.cx.tray;
        parts.extend([
            self.flip(
                "Close to tray",
                if tray {
                    "Closing the window keeps Yapfast running in the system tray, with any call. Quit from the tray icon's menu."
                } else {
                    "No system tray is running, so closing the window quits Yapfast."
                },
                prefs.close_to_tray.unwrap_or(true),
                Pref::CloseToTray,
            ),
            self.flip(
                "Allow multiple windows",
                "Starting Yapfast while it runs opens another Yapfast, with its own window and tray icon. Off, it brings the open window forward.",
                prefs.multiple_windows,
                Pref::MultipleWindows,
            ),
            self.flip(
                "Render with the GPU",
                "Hardware acceleration. Off, Yapfast draws on the processor, which uses about half the memory.",
                prefs.gpu_rendering,
                Pref::GpuRendering,
            ),
        ]);
        parts.extend(self.restart_row());
        parts.extend([
            self.flip(
                "Encode streams with the GPU",
                "Screen sharing uses the graphics card's video encoder, which takes almost no processor time and looks better at low bitrates. Off, or without one, Yapfast encodes on the processor.",
                self.cx.layout.voice.gpu_encoding.unwrap_or(true),
                Pref::GpuEncoding,
            ),
            self.flip(
                "Enhanced live preview quality",
                "Show your own preview at the stream's resolution and frame rate. Uses more resources and applies to the next stream.",
                self.cx.layout.voice.enhanced_live_preview,
                Pref::EnhancedLivePreview,
            ),
            self.network_section(),
            self.flip(
                "Developer Mode",
                "Menus offer Copy ID for servers, channels and people, which helps when you write apps that use the Discord API.",
                self.cx.layout.developer_mode,
                Pref::DeveloperMode,
            ),
            text("Icons from Solar by 480 Design (CC BY 4.0), many of them adapted, and from Lucide (ISC).")
                .size(12)
                .color(theme.faint)
                .into(),
        ]);
        form::page(parts)
    }

    /// The proxy for Discord’s connections.
    fn network_section(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let network = &self.cx.layout.network;
        let mut parts = vec![form::heading(theme, "NETWORK")];
        parts.push(
            column![
                text("Proxy").size(14).color(theme.text),
                form::field(
                    theme,
                    "settings-network-proxy",
                    "socks5h://127.0.0.1:1080 or http://user:password@host:8080",
                    &network.proxy,
                )
                .on_input(|text| pref(Pref::NetworkProxy(text))),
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
            "Yapfast switches to the GPU when it restarts. Restarting leaves any call."
        } else {
            "Yapfast switches to the processor when it restarts. Restarting leaves any call."
        };
        let ink = crate::theme::rgb(theme.text);
        let restart = action(
            theme,
            "Restart Yapfast",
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
