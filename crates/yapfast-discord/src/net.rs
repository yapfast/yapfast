//! Network settings for places where Discord is blocked or slowed: a proxy
//! for every HTTPS request and WebSocket Discord's connection makes and for
//! the hCaptcha its captchas load ([`crate::captcha`]), and
//! packets sent before a call's address discovery. Both are off unless the
//! person turns them on (Settings → Advanced → Network).
//!
//! Priming is Discord Drover's trick, read from its source
//! (`drover.dpr`, `MyWSASendTo`): before the first packet on a call's UDP
//! socket, the 74-byte address discovery, it sends a packet of its own if
//! one is set, then two one-byte packets, `00` and `01`, to the same server
//! from the same port, and waits 50 ms. A filter that blocks flows opening
//! with Discord's discovery sees some other flow. The call's audio itself
//! is never proxied: Drover's isn't either, and SOCKS5's UDP relay is rare.

use std::{
    sync::{PoisonError, RwLock},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use base64::Engine;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
};

/// The packets Drover sends, in its order: `00`, then `01`.
pub const DROVER_PACKETS: &str = "00, 01";
/// Drover's pause before the discovery goes out.
pub const DROVER_DELAY: Duration = Duration::from_millis(50);
/// The longest pause the setting allows: discovery waits 1 s for each
/// answer, and a join shouldn't wait on the pause more than it does.
pub const MOST_DELAY: Duration = Duration::from_millis(500);

/// How a proxy is spoken to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `http://`: an HTTP proxy, which WebSockets reach through `CONNECT`.
    Http,
    /// `socks5://`: names are looked up here, and the proxy is given
    /// addresses.
    Socks5,
    /// `socks5h://`: the proxy looks names up, where this network's own
    /// lookups are blocked or poisoned.
    Socks5h,
}

/// A proxy, as its URL names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proxy {
    pub kind: Kind,
    pub host: String,
    pub port: u16,
    /// A login, sent as the proxy asks for it.
    pub login: Option<(String, String)>,
    /// The URL as written, which reqwest reads itself.
    url: String,
}

impl Proxy {
    /// Reads `http://`, `socks5://` or `socks5h://` URLs, with an optional
    /// `user:password@` and port (8080 for HTTP and 1080 for SOCKS if none).
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        let url = url::Url::parse(text).with_context(|| format!("{text:?} isn't a proxy URL"))?;
        let kind = match url.scheme() {
            "http" => Kind::Http,
            "socks5" => Kind::Socks5,
            "socks5h" => Kind::Socks5h,
            other => {
                bail!("Yapfast can't use a {other}:// proxy; use http://, socks5:// or socks5h://")
            }
        };
        let Some(host) = url.host_str().filter(|host| !host.is_empty()) else {
            bail!("the proxy URL has no host");
        };
        let host = host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let port = url.port().unwrap_or(match kind {
            Kind::Http => 8080,
            Kind::Socks5 | Kind::Socks5h => 1080,
        });
        let decode = |part: &str| {
            percent_decode(part).with_context(|| "the proxy login isn't valid UTF-8".to_owned())
        };
        let login = (!url.username().is_empty())
            .then(|| -> Result<_> {
                Ok((
                    decode(url.username())?,
                    decode(url.password().unwrap_or(""))?,
                ))
            })
            .transpose()?;
        Ok(Self {
            kind,
            host,
            port,
            login,
            url: text.to_owned(),
        })
    }

    /// The proxy for reqwest, for all of a client's requests.
    pub(crate) fn for_reqwest(&self) -> reqwest::Result<reqwest::Proxy> {
        reqwest::Proxy::all(&self.url)
    }

    /// A TCP stream to `host:port` through the proxy, ready for TLS.
    pub(crate) async fn tunnel(&self, host: &str, port: u16) -> Result<TcpStream> {
        let mut stream = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .with_context(|| format!("couldn't reach the proxy at {}:{}", self.host, self.port))?;
        match self.kind {
            Kind::Http => self.http_connect(&mut stream, host, port).await?,
            Kind::Socks5 | Kind::Socks5h => self.socks5_connect(&mut stream, host, port).await?,
        }
        Ok(stream)
    }

    async fn http_connect(&self, stream: &mut TcpStream, host: &str, port: u16) -> Result<()> {
        let target = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
        if let Some((user, password)) = &self.login {
            let login =
                base64::engine::general_purpose::STANDARD.encode(format!("{user}:{password}"));
            request.push_str("Proxy-Authorization: Basic ");
            request.push_str(&login);
            request.push_str("\r\n");
        }
        request.push_str("\r\n");
        stream.write_all(request.as_bytes()).await?;
        // The answer's head, a byte at a time so nothing of the tunnel's is
        // read with it; a head is short.
        let mut head = Vec::with_capacity(128);
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > 8 * 1024 {
                bail!("the proxy's answer to CONNECT is too long");
            }
            let byte = stream
                .read_u8()
                .await
                .context("the proxy closed the connection")?;
            head.push(byte);
        }
        let status = String::from_utf8_lossy(&head);
        let line = status.lines().next().unwrap_or_default();
        let code = line.split_whitespace().nth(1).unwrap_or_default();
        if code != "200" {
            bail!("the proxy refused the tunnel: {line}");
        }
        Ok(())
    }

    async fn socks5_connect(&self, stream: &mut TcpStream, host: &str, port: u16) -> Result<()> {
        // Greeting: no login, or a username and password if there's one.
        let greeting: &[u8] = if self.login.is_some() {
            &[5, 2, 0, 2]
        } else {
            &[5, 1, 0]
        };
        stream.write_all(greeting).await?;
        let mut chosen = [0u8; 2];
        stream.read_exact(&mut chosen).await?;
        match (chosen, &self.login) {
            ([5, 0], _) => {}
            ([5, 2], Some((user, password))) => {
                let (user, password) = (user.as_bytes(), password.as_bytes());
                let (Ok(user_length), Ok(password_length)) =
                    (u8::try_from(user.len()), u8::try_from(password.len()))
                else {
                    bail!("a SOCKS5 login is at most 255 bytes each");
                };
                let mut login = vec![1, user_length];
                login.extend_from_slice(user);
                login.push(password_length);
                login.extend_from_slice(password);
                stream.write_all(&login).await?;
                let mut answer = [0u8; 2];
                stream.read_exact(&mut answer).await?;
                if answer[1] != 0 {
                    bail!("the SOCKS5 proxy refused the login");
                }
            }
            ([5, 0xff], _) => bail!("the SOCKS5 proxy accepts none of Yapfast's ways to log in"),
            (other, _) => bail!("the proxy didn't answer as a SOCKS5 proxy ({other:?})"),
        }
        let mut request = vec![5, 1, 0];
        let ip = match self.kind {
            Kind::Socks5h => host.parse::<std::net::IpAddr>().ok(),
            _ => match host.parse() {
                Ok(ip) => Some(ip),
                Err(_) => Some(
                    tokio::net::lookup_host((host, port))
                        .await
                        .with_context(|| format!("couldn't look up {host}"))?
                        .next()
                        .with_context(|| format!("{host} has no address"))?
                        .ip(),
                ),
            },
        };
        match ip {
            Some(std::net::IpAddr::V4(ip)) => {
                request.push(1);
                request.extend_from_slice(&ip.octets());
            }
            Some(std::net::IpAddr::V6(ip)) => {
                request.push(4);
                request.extend_from_slice(&ip.octets());
            }
            None => {
                let Ok(length) = u8::try_from(host.len()) else {
                    bail!("{host} is too long a name for SOCKS5");
                };
                request.push(3);
                request.push(length);
                request.extend_from_slice(host.as_bytes());
            }
        }
        request.extend_from_slice(&port.to_be_bytes());
        stream.write_all(&request).await?;
        let mut answer = [0u8; 4];
        stream.read_exact(&mut answer).await?;
        if answer[1] != 0 {
            bail!(
                "the SOCKS5 proxy couldn't connect ({})",
                socks5_reply(answer[1])
            );
        }
        // The address the proxy bound, which says nothing needed here.
        let rest = match answer[3] {
            1 => 4,
            4 => 16,
            3 => usize::from(stream.read_u8().await?),
            other => bail!("the SOCKS5 proxy answered with an address of kind {other}"),
        };
        let mut bound = vec![0u8; rest + 2];
        stream.read_exact(&mut bound).await?;
        Ok(())
    }
}

fn socks5_reply(code: u8) -> &'static str {
    match code {
        1 => "general failure",
        2 => "not allowed by its rules",
        3 => "network unreachable",
        4 => "host unreachable",
        5 => "connection refused",
        6 => "timed out",
        7 => "command not supported",
        8 => "address kind not supported",
        _ => "unknown reply",
    }
}

fn percent_decode(text: &str) -> Result<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%'
            && let Some(hex) = text.get(at + 1..at + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    Ok(String::from_utf8(out)?)
}

/// What's sent before address discovery on a call's UDP socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prime {
    /// Each packet, in order.
    pub packets: Vec<Vec<u8>>,
    /// The pause after them, before discovery.
    pub delay: Duration,
}

impl Prime {
    /// Drover's: `00`, `01`, then 50 ms.
    pub fn drover() -> Self {
        Self {
            packets: vec![vec![0], vec![1]],
            delay: DROVER_DELAY,
        }
    }

    /// Packets written in hex, each set apart by a comma (`00, 01`); spaces
    /// inside one are ignored (`de ad be ef`).
    pub fn parse_packets(text: &str) -> Result<Vec<Vec<u8>>> {
        text.split([',', '\n'])
            .map(str::trim)
            .filter(|packet| !packet.is_empty())
            .map(|packet| {
                let digits: String = packet.chars().filter(|c| !c.is_whitespace()).collect();
                let digits = digits.strip_prefix("0x").unwrap_or(&digits);
                if !digits.len().is_multiple_of(2) {
                    bail!("{packet:?} has an odd number of hex digits");
                }
                if digits.len() > 2 * 1200 {
                    bail!("a packet is at most 1200 bytes, to fit in one datagram");
                }
                (0..digits.len())
                    .step_by(2)
                    .map(|at| {
                        u8::from_str_radix(&digits[at..at + 2], 16)
                            .with_context(|| format!("{packet:?} isn't hex"))
                    })
                    .collect()
            })
            .collect()
    }
}

static PROXY: RwLock<Option<Proxy>> = RwLock::new(None);
static PRIME: RwLock<Option<Prime>> = RwLock::new(None);

/// Sets the proxy Discord's connections made from now on go through, or
/// none. Clients already made keep theirs: the setting says it takes a
/// restart.
pub fn set_proxy(proxy: Option<Proxy>) {
    *PROXY.write().unwrap_or_else(PoisonError::into_inner) = proxy;
}

pub fn proxy() -> Option<Proxy> {
    PROXY.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Sets what the next call joined sends before its discovery, or nothing.
pub fn set_prime(prime: Option<Prime>) {
    *PRIME.write().unwrap_or_else(PoisonError::into_inner) = prime;
}

pub fn prime_setting() -> Option<Prime> {
    PRIME.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The reqwest proxy for a client being built, if one is set.
pub(crate) fn with_proxy(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    match proxy().map(|proxy| proxy.for_reqwest()) {
        Some(Ok(proxy)) => builder.proxy(proxy),
        Some(Err(_)) => {
            tracing::warn!(
                kind = "invalid_proxy",
                "proxy rejected; connecting directly"
            );
            builder
        }
        None => builder,
    }
}

/// Sends `prime`'s packets on `udp`, connected to the voice server, then
/// waits its pause. A packet that can't be sent is passed over: discovery
/// still goes out.
pub(crate) async fn prime(udp: &UdpSocket, prime: &Prime) {
    for packet in &prime.packets {
        if let Err(error) = udp.send(packet).await {
            tracing::debug!(%error, length = packet.len(), "a priming packet wasn't sent");
        }
    }
    tracing::debug!(
        packets = prime.packets.len(),
        delay_ms = prime.delay.as_millis() as u64,
        "voice UDP primed before address discovery"
    );
    tokio::time::sleep(prime.delay.min(MOST_DELAY)).await;
}

/// Whether a UDP datagram was sent. A full Winsock send queue drops
/// this datagram while the socket can still send the next one.
pub(crate) fn udp_packet_sent(result: std::io::Result<usize>) -> std::io::Result<bool> {
    match result {
        Ok(_) => Ok(true),
        // WSAENOBUFS
        Err(error) if cfg!(windows) && error.raw_os_error() == Some(10055) => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    #[test]
    fn reads_proxy_urls() {
        let proxy = Proxy::parse("socks5h://me:p%40ss@127.0.0.1:9050").unwrap();
        assert_eq!(proxy.kind, Kind::Socks5h);
        assert_eq!((proxy.host.as_str(), proxy.port), ("127.0.0.1", 9050));
        assert_eq!(proxy.login, Some(("me".into(), "p@ss".into())));
        let http = Proxy::parse(" http://proxy.example ").unwrap();
        assert_eq!((http.kind, http.port, http.login), (Kind::Http, 8080, None));
        assert!(Proxy::parse("ftp://x").is_err());
        assert!(Proxy::parse("not a url").is_err());
    }

    #[test]
    fn reads_packets_in_hex() {
        assert_eq!(
            Prime::parse_packets(DROVER_PACKETS).unwrap(),
            vec![vec![0], vec![1]]
        );
        assert_eq!(
            Prime::parse_packets("0xdeadbeef, 00 ff\n").unwrap(),
            vec![vec![0xde, 0xad, 0xbe, 0xef], vec![0, 0xff]]
        );
        assert!(Prime::parse_packets("abc").is_err());
        assert!(Prime::parse_packets("zz").is_err());
        assert!(Prime::parse_packets("").unwrap().is_empty());
    }

    /// Drover's order on the wire: each packet, the pause, then discovery,
    /// from the same port.
    #[tokio::test]
    async fn primes_then_discovers_from_the_same_port() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        udp.connect(server.local_addr().unwrap()).await.unwrap();
        let started = std::time::Instant::now();
        prime(&udp, &Prime::drover()).await;
        udp.send(&[7u8; 74]).await.unwrap();
        let mut got = Vec::new();
        let mut buffer = [0u8; 1500];
        for _ in 0..3 {
            let (length, from) = server.recv_from(&mut buffer).await.unwrap();
            assert_eq!(from, udp.local_addr().unwrap());
            got.push((buffer[..length].to_vec(), started.elapsed()));
        }
        assert_eq!(got[0].0, vec![0]);
        assert_eq!(got[1].0, vec![1]);
        assert_eq!(got[2].0, vec![7u8; 74]);
        assert!(got[2].1 >= DROVER_DELAY, "discovery came {:?} in", got[2].1);
    }

    /// A one-connection SOCKS5 proxy with a login, that tunnels to `to`.
    async fn socks5_proxy(to: std::net::SocketAddr) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut greeting = [0u8; 4];
            client.read_exact(&mut greeting).await.unwrap();
            assert_eq!(greeting, [5, 2, 0, 2]);
            client.write_all(&[5, 2]).await.unwrap();
            let mut head = [0u8; 2];
            client.read_exact(&mut head).await.unwrap();
            let mut user = vec![0u8; usize::from(head[1])];
            client.read_exact(&mut user).await.unwrap();
            let length = client.read_u8().await.unwrap();
            let mut password = vec![0u8; usize::from(length)];
            client.read_exact(&mut password).await.unwrap();
            assert_eq!(
                (user.as_slice(), password.as_slice()),
                (&b"me"[..], &b"pw"[..])
            );
            client.write_all(&[1, 0]).await.unwrap();
            let mut request = [0u8; 4];
            client.read_exact(&mut request).await.unwrap();
            assert_eq!(&request[..3], &[5, 1, 0]);
            // socks5h: the name, for the proxy to look up.
            assert_eq!(request[3], 3);
            let length = client.read_u8().await.unwrap();
            let mut name = vec![0u8; usize::from(length) + 2];
            client.read_exact(&mut name).await.unwrap();
            assert_eq!(&name[..usize::from(length)], b"localhost");
            client
                .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0])
                .await
                .unwrap();
            let mut server = TcpStream::connect(to).await.unwrap();
            tokio::io::copy_bidirectional(&mut client, &mut server)
                .await
                .ok();
        });
        at
    }

    /// An HTTP proxy that takes one CONNECT and tunnels it to `to`.
    async fn http_proxy(to: std::net::SocketAddr) -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(client.read_u8().await.unwrap());
            }
            let head = String::from_utf8(head).unwrap();
            assert!(head.starts_with("CONNECT localhost:"), "{head}");
            assert!(
                head.contains("Proxy-Authorization: Basic bWU6cHc=\r\n"),
                "{head}"
            );
            client
                .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .await
                .unwrap();
            let mut server = TcpStream::connect(to).await.unwrap();
            tokio::io::copy_bidirectional(&mut client, &mut server)
                .await
                .ok();
        });
        at
    }

    /// An echo server standing in for Discord.
    async fn echo() -> std::net::SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (mut read, mut write) = stream.split();
            tokio::io::copy(&mut read, &mut write).await.ok();
        });
        at
    }

    async fn round_trip(proxy: &Proxy, to: std::net::SocketAddr) {
        let mut stream = proxy.tunnel("localhost", to.port()).await.unwrap();
        stream.write_all(b"hello discord").await.unwrap();
        let mut back = [0u8; 13];
        stream.read_exact(&mut back).await.unwrap();
        assert_eq!(&back, b"hello discord");
    }

    #[tokio::test]
    async fn tunnels_through_socks5_with_a_login() {
        let to = echo().await;
        let at = socks5_proxy(to).await;
        let proxy = Proxy::parse(&format!("socks5h://me:pw@{at}")).unwrap();
        round_trip(&proxy, to).await;
    }

    #[tokio::test]
    async fn tunnels_through_an_http_proxy_with_a_login() {
        let to = echo().await;
        let at = http_proxy(to).await;
        let proxy = Proxy::parse(&format!("http://me:pw@{at}")).unwrap();
        round_trip(&proxy, to).await;
    }

    #[tokio::test]
    async fn a_refused_tunnel_says_so() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(client.read_u8().await.unwrap());
            }
            client
                .write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                .await
                .unwrap();
        });
        let proxy = Proxy::parse(&format!("http://{at}")).unwrap();
        let error = proxy.tunnel("localhost", 443).await.unwrap_err();
        assert!(error.to_string().contains("407"), "{error}");
    }
}
