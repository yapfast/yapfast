//! Discord connection preferences shared by the window and startup.
use serde::Deserialize;
use std::time::Duration;
use yapfast_discord::net;

pub fn set_voice_priority(enabled: bool) {
    yapfast_discord::voice_qos::set_enabled(enabled);
    crate::voice_settings::changed();
}

/// Settings → Advanced → Network, for places where Discord is blocked or
/// slowed: packets sent before a call's address discovery, as Discord
/// Drover sends them, and a proxy for Discord's HTTPS and WebSockets. Off
/// unless turned on; see `yapfast_discord::net`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default)]
pub struct Network {
    pub voice_prime: bool,
    /// The packets, in hex, each set apart by a comma; none set is
    /// Drover's `00, 01`.
    pub prime_packets: Option<String>,
    /// A packet of the person's own, in hex, sent before those, as
    /// Drover's `drover-packet.bin`.
    pub prime_extra: String,
    /// The pause before discovery, in ms; none set is Drover's 50.
    pub prime_delay_ms: Option<u32>,
    /// `http://`, `socks5://` or `socks5h://`, with an optional login;
    /// empty for none. It takes effect at the next start.
    pub proxy: String,
}

impl Network {
    pub const MAX_DELAY_MS: u32 = net::MOST_DELAY.as_millis() as u32;
    pub const DEFAULT_PACKETS: &str = net::DROVER_PACKETS;

    pub fn validate_prime(&self) -> Result<(), String> {
        self.prime().map(drop)
    }

    pub fn proxy_changed(&self) -> Result<bool, String> {
        Ok(self.proxy()? != net::proxy())
    }

    pub fn packets_text(&self) -> &str {
        self.prime_packets
            .as_deref()
            .unwrap_or(Self::DEFAULT_PACKETS)
    }

    pub fn delay_ms(&self) -> u32 {
        let most = Self::MAX_DELAY_MS;
        self.prime_delay_ms
            .unwrap_or(net::DROVER_DELAY.as_millis() as u32)
            .min(most)
    }

    /// What the next call sends before discovery, or why it can't be read.
    fn prime(&self) -> Result<Option<net::Prime>, String> {
        use net::Prime;
        if !self.voice_prime {
            return Ok(None);
        }
        let mut packets =
            Prime::parse_packets(&self.prime_extra).map_err(|error| error.to_string())?;
        packets
            .extend(Prime::parse_packets(self.packets_text()).map_err(|error| error.to_string())?);
        Ok(Some(Prime {
            packets,
            delay: Duration::from_millis(u64::from(self.delay_ms())),
        }))
    }

    /// The proxy, or why it can't be read; none while the field is empty.
    fn proxy(&self) -> Result<Option<net::Proxy>, String> {
        if self.proxy.trim().is_empty() {
            return Ok(None);
        }
        net::Proxy::parse(&self.proxy)
            .map(Some)
            .map_err(|error| format!("{error:#}"))
    }

    /// Priming as set now. A setting that can't be read sends nothing.
    pub fn apply_prime(&self) {
        let prime = self.prime().unwrap_or_else(|error| {
            tracing::warn!(%error, "the voice priming packets can't be read; none are sent");
            None
        });
        net::set_prime(prime);
    }

    /// Both, as Yapfast starts: the proxy before any connection is made.
    pub fn apply_at_start(&self) {
        self.apply_prime();
        let proxy = self.proxy().unwrap_or_else(|error| {
            tracing::warn!(%error, "the proxy setting can't be read; connecting directly");
            None
        });
        if let Some(proxy) = &proxy {
            tracing::info!(host = %proxy.host, port = proxy.port, "Discord's connections go through a proxy");
        }
        net::set_proxy(proxy);
    }
}

#[cfg(test)]
mod tests {
    use super::Network;
    #[test]
    fn saved_network_settings_validate_before_applying() {
        let mut n: Network =
            serde_json::from_str(r#"{"prime_delay_ms":9999,"prime_extra":"zz","proxy":"bogus"}"#)
                .unwrap();
        assert_eq!(n.delay_ms(), Network::MAX_DELAY_MS);
        assert!(n.validate_prime().is_ok());
        n.voice_prime = true;
        assert!(n.validate_prime().is_err());
        assert!(n.proxy_changed().is_err());
        n.prime_extra.clear();
        assert_eq!(n.prime().unwrap().unwrap().packets, vec![vec![0], vec![1]]);
    }
}
