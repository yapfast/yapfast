//! The proxy for Discord's HTTPS, WebSockets and captcha, configured in
//! Settings → Advanced → Network, and the UDP packets sent before voice
//! address discovery on the call's own socket.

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

/// Drover's pause before the discovery goes out.
const DROVER_DELAY: Duration = Duration::from_millis(50);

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

static PROXY: RwLock<Option<Proxy>> = RwLock::new(None);

/// Sets the proxy Discord's connections made from now on go through, or
/// none. Clients already made keep theirs: the setting says it takes a
/// restart.
pub fn set_proxy(proxy: Option<Proxy>) {
    *PROXY.write().unwrap_or_else(PoisonError::into_inner) = proxy;
}

pub fn proxy() -> Option<Proxy> {
    PROXY.read().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The reqwest proxy for a client being built, if one is set.
pub(crate) fn with_proxy(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    match proxy().map(|proxy| proxy.for_reqwest()) {
        Some(Ok(proxy)) => builder.proxy(proxy),
        Some(Err(error)) => {
            tracing::warn!(%error, "the proxy setting can't be used; connecting directly");
            builder
        }
        None => builder,
    }
}

/// Sends the two short datagrams before Discord voice address discovery.
pub(crate) async fn prime(udp: &UdpSocket) {
    for packet in [[0], [1]] {
        if let Err(error) = udp.send(&packet).await {
            tracing::debug!(%error, "a priming packet wasn't sent");
        }
    }
    tokio::time::sleep(DROVER_DELAY).await;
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

    /// Drover's order on the wire: each packet, the pause, then discovery,
    /// from the same port.
    #[tokio::test]
    async fn primes_then_discovers_from_the_same_port() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        udp.connect(server.local_addr().unwrap()).await.unwrap();
        let started = std::time::Instant::now();
        prime(&udp).await;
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
