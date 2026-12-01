//! Background UDP latency measurements for Discord's advertised RTC regions.

use std::{
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use futures_util::{StreamExt, stream::FuturesUnordered};
use serde::Deserialize;
use tokio::{
    net::UdpSocket,
    task::JoinHandle,
    time::{Instant, sleep, timeout},
};

const ENDPOINT: &str = "https://latency.discord.media/rtc?v=2";
const FETCH_TIMEOUT: Duration = Duration::from_secs(4);
const PROBE_TIMEOUT: Duration = Duration::from_millis(750);
/// Discord's client fetches the probe addresses 1 to 31 seconds after
/// connecting, then every 6 hours.
const FIRST_FETCH_MS: std::ops::Range<u64> = 1_000..31_000;
const REFETCH: Duration = Duration::from_secs(6 * 60 * 60);
/// It measures again only when its ranking is older than this, or the
/// regions offered changed, or it has none.
const RETEST: Duration = Duration::from_secs(60 * 60);
const MAX_RESPONSE: usize = 16 * 1024;
const MAX_REGIONS: usize = 8;
const SAMPLES: usize = 3;
const REQUEST: u32 = 0x1337_cafe;
const RESPONSE: u32 = 0x1337_f00d;

#[derive(Deserialize)]
struct Region {
    region: String,
    ips: Vec<String>,
}

/// The last measurement, kept for the whole run as Discord's client keeps
/// its `RTCRegionStore`, so a new gateway connection doesn't measure again.
struct Tested {
    at: Option<Instant>,
    /// The regions offered when the ranking was made.
    offered: Vec<String>,
    ranked: Option<Vec<String>>,
}

static TESTED: Mutex<Tested> = Mutex::new(Tested {
    at: None,
    offered: Vec::new(),
    ranked: None,
});

fn tested() -> MutexGuard<'static, Tested> {
    TESTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Measures in the background while a gateway connection lasts.
pub(crate) struct Ranking {
    task: JoinHandle<()>,
}

impl Ranking {
    pub(crate) fn start() -> Self {
        let task = tokio::spawn(async move {
            let Ok(http) = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(FETCH_TIMEOUT)
                .build()
            else {
                return;
            };
            sleep(Duration::from_millis(rand::random_range(FIRST_FETCH_MS))).await;
            loop {
                refresh(&http).await;
                sleep(REFETCH).await;
            }
        });
        Self { task }
    }
}

impl Drop for Ranking {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Hands `use_regions` the measured ranking, if there is one yet.
pub(crate) fn with_regions<T>(use_regions: impl FnOnce(Option<&[String]>) -> T) -> T {
    use_regions(tested().ranked.as_deref())
}

async fn refresh(http: &reqwest::Client) {
    let regions = match candidates(http).await {
        Ok(regions) => regions,
        Err(error) => {
            tracing::debug!(%error, "could not fetch Discord RTC probe addresses");
            return;
        }
    };
    let offered: Vec<_> = regions.iter().map(|region| region.region.clone()).collect();
    let due = {
        let tested = tested();
        tested.ranked.is_none()
            || tested.offered != offered
            || tested.at.is_none_or(|at| at.elapsed() >= RETEST)
    };
    if !due {
        return;
    }
    let ranked = measure(regions).await;
    let mut tested = tested();
    if !ranked.is_empty() {
        tested.offered = offered;
        tested.ranked = Some(ranked);
    }
    tested.at = Some(Instant::now());
}

async fn candidates(http: &reqwest::Client) -> anyhow::Result<Vec<Region>> {
    let mut response = http.get(ENDPOINT).send().await?.error_for_status()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            chunk.len() <= MAX_RESPONSE - body.len(),
            "oversized RTC region list"
        );
        body.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&body)?)
}

async fn measure(regions: Vec<Region>) -> Vec<String> {
    let mut probes = FuturesUnordered::new();
    let mut measured: Vec<_> = regions
        .into_iter()
        .filter(|region| !region.region.is_empty())
        .take(MAX_REGIONS)
        .map(|region| (region.region, region.ips, Vec::new()))
        .collect();
    for (index, (_, addresses, _)) in measured.iter().enumerate() {
        let mut seen = Vec::new();
        for address in addresses
            .iter()
            .filter_map(|address| probe_address(address))
        {
            if seen.contains(&address) {
                continue;
            }
            seen.push(address);
            probes.push(async move { (index, ping(address).await) });
            if seen.len() == SAMPLES {
                break;
            }
        }
    }
    while let Some((index, rtt)) = probes.next().await {
        if let Some(rtt) = rtt {
            measured[index].2.push(rtt);
        }
    }
    let mut ranked: Vec<_> = measured
        .into_iter()
        .filter_map(|(region, _, mut samples)| {
            samples.sort_unstable();
            samples.get(samples.len() / 2).map(|&rtt| (region, rtt))
        })
        .collect();
    ranked.sort_by_key(|(_, rtt)| *rtt);
    tracing::debug!(
        ?ranked,
        "measured UDP round-trip times for Discord voice regions"
    );
    ranked.into_iter().map(|(region, _)| region).collect()
}

fn probe_address(address: &str) -> Option<SocketAddrV4> {
    let address = address.parse::<SocketAddrV4>().ok()?;
    let ip = address.ip();
    let [first, second, _, _] = ip.octets();
    let public = first != 0
        && first < 224
        && !(first == 100 && (64..128).contains(&second))
        && !(first == 198 && matches!(second, 18 | 19))
        && !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation();
    (public && address.port() != 0).then_some(address)
}

async fn ping(address: SocketAddrV4) -> Option<Duration> {
    let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))
        .await
        .ok()?;
    socket.connect(SocketAddr::V4(address)).await.ok()?;
    let sequence = rand::random::<u32>();
    let mut packet = [0; 8];
    packet[..4].copy_from_slice(&REQUEST.to_be_bytes());
    packet[4..].copy_from_slice(&sequence.to_be_bytes());
    let started = Instant::now();
    socket.send(&packet).await.ok()?;
    packet[..4].copy_from_slice(&RESPONSE.to_be_bytes());
    timeout(PROBE_TIMEOUT, async {
        let mut response = [0; 9];
        loop {
            let size = socket.recv(&mut response).await.ok()?;
            if size == packet.len() && response[..size] == packet {
                return Some(started.elapsed());
            }
        }
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn latency_probe_checks_the_response_magic_and_sequence() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let SocketAddr::V4(address) = server.local_addr().unwrap() else {
            unreachable!()
        };
        let (rtt, ()) = tokio::join!(ping(address), async {
            let mut packet = [0; 8];
            let (size, source) = server.recv_from(&mut packet).await.unwrap();
            assert_eq!(size, packet.len());
            assert_eq!(packet[..4], REQUEST.to_be_bytes());
            // Matching the sequence alone is insufficient.
            server.send_to(&packet, source).await.unwrap();
            packet[..4].copy_from_slice(&RESPONSE.to_be_bytes());
            packet[7] ^= 1;
            server.send_to(&packet, source).await.unwrap();
            packet[7] ^= 1;
            server.send_to(&packet, source).await.unwrap();
        });
        assert!(rtt.is_some());
        assert!(probe_address("127.0.0.1:50000").is_none());
    }
}
