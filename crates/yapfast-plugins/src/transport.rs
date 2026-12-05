//! The socket a plugin's request actually opens.
//!
//! The gate decides and resolves; this does what the plan says and nothing else.
//! That is the whole point of the split: the addresses are found once, checked,
//! and then pinned, so a second lookup, the one a DNS-rebinding server is
//! waiting for, can't move the connection somewhere the gate never saw. Every
//! checked address is tried, not just the first, so a name whose first address
//! can't be reached (IPv6 with no working route) still reaches its others.
//!
//! One connection per request, nothing kept between them: no cookie jar, no
//! pool, and no proxy, because a proxy picks the address and the gate already
//! did.

use std::net::SocketAddr;

use anyhow::{Context, Result, anyhow};
use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use futures_util::stream::BoxStream;

use crate::network::{ConnectPlan, Served, Transport};

/// How long a plugin's request may take to connect.
const CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a plugin's request may take altogether, body included: a 16 MiB
/// answer, the most a manifest may ask for, at well under 1 Mbit/s.
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(180);

/// How much of a streamed file is read from disk at once.
const FILE_PIECE: usize = 256 * 1024;

/// A file body as it goes: what comes before it, the file a piece at a time,
/// each piece read off the runtime's threads, and what comes after. At most
/// one piece is in memory, and no more than the size the gate was told is
/// sent, so a file that grows while it uploads can't outrun its length.
fn file_stream(
    body: std::sync::Arc<crate::network::FileBody>,
) -> BoxStream<'static, std::io::Result<Vec<u8>>> {
    use std::io::Read;
    let before = futures_util::stream::iter([Ok(body.before.clone())]);
    let after = futures_util::stream::iter([Ok(body.after.clone())]);
    let start = (body.path.clone(), None::<std::fs::File>, body.size);
    let pieces = futures_util::stream::unfold(Some(start), |state| async move {
        let (path, file, left) = state?;
        if left == 0 {
            return None;
        }
        let read = tokio::task::spawn_blocking(move || {
            let mut file = match file {
                Some(file) => file,
                None => std::fs::File::open(&path)?,
            };
            let mut piece = vec![0; FILE_PIECE.min(left as usize)];
            let read = file.read(&mut piece)?;
            if read == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "the file got shorter while it was being sent",
                ));
            }
            piece.truncate(read);
            Ok((path, file, piece))
        })
        .await;
        match read {
            Ok(Ok((path, file, piece))) => {
                let left = left - piece.len() as u64;
                Some((Ok(piece), Some((path, Some(file), left))))
            }
            Ok(Err(error)) => Some((Err(error), None)),
            Err(error) => Some((Err(std::io::Error::other(error)), None)),
        }
    });
    before.chain(pieces).chain(after).boxed()
}

/// Opens one connection per request, to the addresses the gate resolved.
#[derive(Debug, Default)]
pub struct PinnedTransport;

impl Transport for PinnedTransport {
    fn send(&self, plan: ConnectPlan) -> BoxFuture<'static, Result<Served>> {
        Box::pin(send_pinned(plan, Vec::new()))
    }
}

/// The one name a request's client can look up, and the addresses it answers
/// with: those the gate checked, in the order it resolved them.
///
/// The client has no other resolver. A name that isn't the plan's gets an
/// error, not a lookup, so no path through the client (a different spelling,
/// a redirect that slipped through) can ever ask DNS again after the check.
struct PinnedNames {
    host: String,
    addresses: Vec<SocketAddr>,
}

impl reqwest::dns::Resolve for PinnedNames {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let answer: Result<reqwest::dns::Addrs, Box<dyn std::error::Error + Send + Sync>> =
            if name.as_str().eq_ignore_ascii_case(&self.host) {
                Ok(Box::new(self.addresses.clone().into_iter()))
            } else {
                Err(format!(
                    "`{}` isn't the name this request was checked for",
                    name.as_str()
                )
                .into())
            };
        Box::pin(std::future::ready(answer))
    }
}

/// The URL a plan asks for: its host as written, an IPv6 one in brackets.
fn plan_url(plan: &ConnectPlan) -> String {
    if plan.host.contains(':') {
        format!("https://[{}]:{}{}", plan.host, plan.port, plan.path)
    } else {
        format!("https://{}:{}{}", plan.host, plan.port, plan.path)
    }
}

/// Sends `plan`. `roots`, when there are any, are the only certificates
/// trusted instead of the system's: a test's own server, never the app's.
async fn send_pinned(plan: ConnectPlan, roots: Vec<reqwest::Certificate>) -> Result<Served> {
    // Only the addresses the gate checked, and every one of them: a
    // name that has an IPv6 address the computer can't route to (an
    // AAAA answer with no working IPv6, common on Windows, which puts
    // IPv6 first) would otherwise fail every request while its IPv4
    // address works. The connector tries them as Happy Eyeballs does
    // (RFC 6555): the first address's family in order, each with an
    // equal share of CONNECT_TIMEOUT, and the other family from
    // 300 ms on, the first connection to succeed winning. All of it,
    // TLS included, stays inside CONNECT_TIMEOUT.
    if plan.addresses.is_empty() {
        return Err(anyhow!("`{}` has no address to connect to", plan.host));
    }
    let pinned = PinnedNames {
        host: plan.host.clone(),
        addresses: plan
            .addresses
            .iter()
            .map(|address| SocketAddr::new(*address, plan.port))
            .collect(),
    };
    let mut builder = reqwest::Client::builder()
        // A proxy would resolve the name again and pick the address.
        .no_proxy()
        // The gate follows redirects itself, one checked hop at a time.
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(std::sync::Arc::new(pinned))
        .https_only(true)
        .pool_max_idle_per_host(0)
        // A server that accepts and never answers would otherwise hold
        // one of the plugin's four places, and one of sixteen in all,
        // for as long as the app runs.
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT);
    if !roots.is_empty() {
        builder = builder.tls_certs_only(roots);
    }
    let client = builder
        .build()
        .context("the plugin's HTTP client couldn't be built")?;

    let url = plan_url(&plan);
    let method = reqwest::Method::from_bytes(plan.method.as_bytes())
        .with_context(|| format!("`{}` isn't an HTTP method", plan.method))?;
    let mut request = client.request(method, url);
    // A form made here says its own type, with its boundary.
    let own_type = plan
        .file
        .as_ref()
        .is_some_and(|file| file.content_type.is_some());
    for (name, value) in &plan.headers {
        // reqwest writes these from the request it is building, and a
        // plan's copy would either double them or contradict it.
        if name.eq_ignore_ascii_case("host")
            || name.eq_ignore_ascii_case("content-length")
            || own_type && name.eq_ignore_ascii_case("content-type")
        {
            continue;
        }
        request = request.header(name.as_str(), value.as_str());
    }
    if let Some(body) = &plan.body {
        request = request.body(body.to_vec());
    }
    if let Some(file) = &plan.file {
        // A stream says no length of its own, and many file hosts
        // refuse a chunked upload, so the length goes as a header.
        request = request.header(reqwest::header::CONTENT_LENGTH, file.length());
        if let Some(kind) = &file.content_type {
            request = request.header(reqwest::header::CONTENT_TYPE, kind.as_str());
        }
        request = request.body(reqwest::Body::wrap_stream(file_stream(file.clone())));
    }

    let response = request.send().await.context("the request failed")?;
    let status = response.status().as_u16();
    // What answered, which after a redirect is the last hop's name.
    let url = response.url().to_string();
    let headers = response
        .headers()
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|value| (name.to_string(), value.to_owned()))
        })
        .collect();
    // Streamed, so a body over its cap is stopped by dropping this
    // rather than by having already held all of it.
    let body: BoxStream<'static, Result<Vec<u8>>> = response
        .bytes_stream()
        .map(|chunk| {
            chunk
                .map(|bytes| bytes.to_vec())
                .map_err(anyhow::Error::from)
        })
        .boxed();
    Ok(Served {
        status,
        headers,
        url,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file body goes as the bytes before it, the file in pieces and the
    /// bytes after, and no more of the file than the size it was given.
    #[test]
    fn a_file_body_streams_its_form_around_the_file() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("big.bin");
        let file: Vec<u8> = (0..FILE_PIECE * 2 + 10).map(|n| n as u8).collect();
        std::fs::write(&path, &file).expect("a file");
        let body = std::sync::Arc::new(crate::network::FileBody {
            path,
            size: (FILE_PIECE * 2 + 5) as u64,
            before: b"<".to_vec(),
            after: b">".to_vec(),
            content_type: None,
        });
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let pieces: Vec<Vec<u8>> = runtime.block_on(async {
            file_stream(body)
                .map(|piece| piece.expect("a piece"))
                .collect()
                .await
        });
        let sent: Vec<u8> = pieces.concat();
        assert_eq!(sent.len(), FILE_PIECE * 2 + 5 + 2);
        assert_eq!(sent[0], b'<');
        assert_eq!(&sent[1..sent.len() - 1], &file[..FILE_PIECE * 2 + 5]);
        assert_eq!(*sent.last().unwrap(), b'>');
        assert!(pieces.iter().all(|piece| piece.len() <= FILE_PIECE));
    }

    // Every address a plan has, tried in turn and across families. The server
    // below speaks TLS for `pinned.test` and `localhost` under a CA made for
    // these tests alone; its key signs nothing else. `pinned.test` has no DNS
    // anywhere, so a request to it that succeeds was never looked up.

    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[cfg(target_os = "linux")]
    use std::time::{Duration, Instant};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const TEST_CA: &str = "\
-----BEGIN CERTIFICATE-----
MIIBmzCCAUKgAwIBAgIUVmTTBPLQgFXxyIgftYdYVTOjH/UwCgYIKoZIzj0EAwIw
KzEpMCcGA1UEAwwgeWFwZmFzdCBwbHVnaW4gdHJhbnNwb3J0IHRlc3QgQ0EwIBcN
MjYxMjAzMjM0MjA5WhgPMjEyNjExMDkyMzQyMDlaMCsxKTAnBgNVBAMMIHlhcGZh
c3QgcGx1Z2luIHRyYW5zcG9ydCB0ZXN0IENBMFkwEwYHKoZIzj0CAQYIKoZIzj0D
AQcDQgAEpeaMswyQWCUU4BwWR3RhmUT2vw4+UaHSBIRIpTr4H8TXrbGqyaCr7HmN
+Ai8nlQ176dqqaugPvDUs9Y+nktQgqNCMEAwHQYDVR0OBBYEFMPGg5Qjeb94L10+
Hk4stckKOCAxMA8GA1UdEwEB/wQFMAMBAf8wDgYDVR0PAQH/BAQDAgEGMAoGCCqG
SM49BAMCA0cAMEQCICEDmhZlLqKflaSgFhpBhJRinW+NU0erZGgeyA1feWLNAiBk
x6k501lg2MolaSnXepUmsZx89YJK/mgI6jno0NIGvg==
-----END CERTIFICATE-----
";

    const TEST_CERT: &str = "\
-----BEGIN CERTIFICATE-----
MIIBnTCCAUOgAwIBAgIUBklE1P/W0E7mXnHz02FcDsp2Bp8wCgYIKoZIzj0EAwIw
KzEpMCcGA1UEAwwgeWFwZmFzdCBwbHVnaW4gdHJhbnNwb3J0IHRlc3QgQ0EwIBcN
MjYxMjAzMjM0MjEwWhgPMjEyNjExMDkyMzQyMTBaMBYxFDASBgNVBAMMC3Bpbm5l
ZC50ZXN0MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAE9I9lvGwOKkAs1EuCT3Wr
M9ffDQoxTqcJqpxOKExFUZ1Tul5kjgJnkjn6McuCnloO8/HUFoVAC79TE2rTBL7v
KKNYMFYwDAYDVR0TAQH/BAIwADAOBgNVHQ8BAf8EBAMCB4AwEwYDVR0lBAwwCgYI
KwYBBQUHAwEwIQYDVR0RBBowGIILcGlubmVkLnRlc3SCCWxvY2FsaG9zdDAKBggq
hkjOPQQDAgNIADBFAiEAlZnV8tR6t7OiNFEe5H6cmM/4LKaREHy3RxFAvEsV2n4C
IGUANrvEc2YbFephoyV/J1eiiO5LBpPns0Q7ActM2B4r
-----END CERTIFICATE-----
";

    const TEST_KEY: &str = "\
-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgIUsBWMvyiLvAiMAG
/kICrHEs5dZgseaWM8uWrm+dQYuhRANCAAT0j2W8bA4qQCzUS4JPdasz198NCjFO
pwmqnE4oTEVRnVO6XmSOAmeSOfoxy4KeWg7z8dQWhUALv1MTatMEvu8o
-----END PRIVATE KEY-----
";

    const ANOTHER_LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2));

    fn runtime() -> tokio::runtime::Runtime {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
    }

    fn roots() -> Vec<reqwest::Certificate> {
        vec![reqwest::Certificate::from_pem(TEST_CA.as_bytes()).expect("the test CA")]
    }

    fn plan(host: &str, port: u16, addresses: &[IpAddr]) -> ConnectPlan {
        ConnectPlan {
            method: "GET".to_owned(),
            host: host.to_owned(),
            port,
            path: "/cover".to_owned(),
            addresses: addresses.to_vec(),
            headers: Vec::new(),
            body: None,
            file: None,
        }
    }

    /// A TLS server on 127.0.0.1 and nowhere else, answering every request
    /// `200 ok`. Its port, and how many connections it has taken.
    async fn serve() -> (u16, Arc<AtomicUsize>) {
        use rustls::pki_types::pem::PemObject;
        let certs = vec![
            rustls::pki_types::CertificateDer::from_pem_slice(TEST_CERT.as_bytes())
                .expect("the test certificate"),
        ];
        let key = rustls::pki_types::PrivateKeyDer::from_pem_slice(TEST_KEY.as_bytes())
            .expect("the test key");
        let config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .expect("a server config");
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("a listener");
        let port = listener.local_addr().expect("its address").port();
        let taken = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&taken);
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                count.fetch_add(1, Ordering::SeqCst);
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    let Ok(mut tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let mut read = Vec::new();
                    let mut piece = [0; 1024];
                    while !read.windows(4).any(|end| end == b"\r\n\r\n") {
                        match tls.read(&mut piece).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => read.extend_from_slice(&piece[..n]),
                        }
                    }
                    let _ = tls
                        .write_all(
                            b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok",
                        )
                        .await;
                    let _ = tls.shutdown().await;
                });
            }
        });
        (port, taken)
    }

    async fn body_of(served: Served) -> Vec<u8> {
        let pieces: Vec<Vec<u8>> = served
            .body
            .map(|piece| piece.expect("a piece"))
            .collect()
            .await;
        pieces.concat()
    }

    /// The Windows tester's case with a refusal: the first address answers
    /// nobody is there, and the request goes to the next one instead of
    /// failing.
    #[test]
    fn the_next_address_is_tried_when_the_first_refuses() {
        runtime().block_on(async {
            let (port, taken) = serve().await;
            let addresses = [ANOTHER_LOOPBACK, IpAddr::V4(Ipv4Addr::LOCALHOST)];
            let served = send_pinned(plan("pinned.test", port, &addresses), roots())
                .await
                .expect("the second address answers");
            assert_eq!(served.status, 200);
            assert_eq!(body_of(served).await, b"ok");
            assert_eq!(taken.load(Ordering::SeqCst), 1);
        });
    }

    /// The Windows tester's case as it happens: an IPv6 address first that
    /// never answers at all, as with an AAAA record and no working IPv6
    /// route. The IPv4 address is started a moment later, not after the
    /// IPv6 one has used up its time.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_other_family_is_tried_when_the_first_never_answers() {
        runtime().block_on(async {
            let (port, taken) = serve().await;
            // A listener whose queue is full drops every new SYN, which is
            // what a black hole looks like from here. Linux queues one
            // connection past a backlog of zero.
            let Ok(socket) = tokio::net::TcpSocket::new_v6() else {
                eprintln!("no IPv6 on this computer; skipped");
                return;
            };
            if socket
                .bind(SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port))
                .is_err()
            {
                eprintln!("[::1]:{port} is taken or there is no IPv6 loopback; skipped");
                return;
            }
            let hole = socket.listen(0).expect("a listener that never accepts");
            let mut fillers = Vec::new();
            loop {
                let connect = tokio::net::TcpStream::connect((Ipv6Addr::LOCALHOST, port));
                match tokio::time::timeout(Duration::from_millis(300), connect).await {
                    Ok(Ok(stream)) => fillers.push(stream),
                    Ok(Err(error)) => panic!("the black hole refused: {error}"),
                    Err(_) => break,
                }
                assert!(fillers.len() < 64, "the queue never filled");
            }

            let addresses = [
                IpAddr::V6(Ipv6Addr::LOCALHOST),
                IpAddr::V4(Ipv4Addr::LOCALHOST),
            ];
            let started = Instant::now();
            let served = send_pinned(plan("pinned.test", port, &addresses), roots())
                .await
                .expect("the IPv4 address answers");
            let took = started.elapsed();
            assert_eq!(served.status, 200);
            assert_eq!(body_of(served).await, b"ok");
            assert_eq!(taken.load(Ordering::SeqCst), 1);
            // Before, this waited out CONNECT_TIMEOUT and failed. Now the
            // IPv4 attempt starts 300 ms in.
            assert!(took < Duration::from_secs(3), "took {took:?}");
            drop((hole, fillers));
        });
    }

    /// When no address answers, the request fails as it did with one: a
    /// connection error under "the request failed", and no other kind.
    #[test]
    fn every_address_failing_fails_as_one_address_did() {
        runtime().block_on(async {
            // A port nothing on 127.0.0.2 or 127.0.0.3 listens on.
            let (port, _taken) = serve().await;
            let one = [ANOTHER_LOOPBACK];
            let all = [ANOTHER_LOOPBACK, IpAddr::V4(Ipv4Addr::new(127, 0, 0, 3))];
            for addresses in [&one[..], &all[..]] {
                let error = match send_pinned(plan("pinned.test", port, addresses), roots()).await {
                    Ok(_) => panic!("nothing listens there"),
                    Err(error) => error,
                };
                assert_eq!(error.to_string(), "the request failed");
                let cause = error
                    .downcast_ref::<reqwest::Error>()
                    .expect("reqwest's own error underneath");
                assert!(cause.is_connect(), "{error:#}");
            }
        });
    }

    /// The client's only resolver answers the plan's name with the plan's
    /// addresses, and any other name with an error rather than a lookup.
    #[test]
    fn a_name_the_plan_did_not_check_is_never_looked_up() {
        use reqwest::dns::Resolve;
        let address = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), 443);
        let names = PinnedNames {
            host: "i.scdn.co".to_owned(),
            addresses: vec![address],
        };
        runtime().block_on(async {
            let found: Vec<SocketAddr> = names
                .resolve("I.SCDN.CO".parse().expect("a name"))
                .await
                .expect("the plan's own name")
                .collect();
            assert_eq!(found, vec![address]);
            assert!(
                names
                    .resolve("example.com".parse().expect("a name"))
                    .await
                    .is_err()
            );
        });
    }

    #[test]
    fn an_ipv6_host_is_written_in_brackets() {
        let address = IpAddr::V6(Ipv6Addr::LOCALHOST);
        assert_eq!(
            plan_url(&plan("::1", 8443, &[address])),
            "https://[::1]:8443/cover"
        );
        assert_eq!(
            plan_url(&plan("i.scdn.co", 443, &[address])),
            "https://i.scdn.co:443/cover"
        );
    }

    /// The real transport, trusting the test CA.
    struct Trusting;

    impl Transport for Trusting {
        fn send(&self, plan: ConnectPlan) -> BoxFuture<'static, Result<Served>> {
            Box::pin(send_pinned(plan, roots()))
        }
    }

    /// `localhost` as a computer with a stale second loopback entry would
    /// resolve it.
    struct TwoLoopbacks;

    impl crate::network::Resolver for TwoLoopbacks {
        fn resolve(&self, _host: String, _port: u16) -> BoxFuture<'static, Result<Vec<IpAddr>>> {
            Box::pin(async { Ok(vec![ANOTHER_LOOPBACK, IpAddr::V4(Ipv4Addr::LOCALHOST)]) })
        }
    }

    /// From the gate to the socket: the gate checks both addresses (loopback,
    /// through `network.local` on its one port), hands them over, and the
    /// answer comes from the second.
    #[test]
    fn the_gate_s_second_checked_address_answers_end_to_end() {
        use yapfast_plugin_api::capability::{Capability, Permissions};
        let folder = tempfile::tempdir().expect("a folder");
        let grants = Arc::new(
            crate::grants::Grants::load(folder.path().join("grants.json")).expect("grants"),
        );
        let gate = crate::network::NetworkGate::new(
            grants,
            Arc::new(Trusting),
            folder.path().join("scratch"),
        )
        .with_resolver(Arc::new(TwoLoopbacks));
        let plugin = yapfast_plugin_api::PluginId::parse("com.example.cover").expect("an id");
        runtime().block_on(async {
            let (port, taken) = serve().await;
            gate.declare(
                &plugin,
                Permissions {
                    capabilities: vec![Capability::NetworkLocal],
                    local_port: Some(port),
                    ..Permissions::default()
                },
            );
            let url = format!("https://localhost:{port}/cover");
            let outcome = gate
                .fetch(&plugin, yapfast_plugin_api::call::HttpRequest::get(url), 0)
                .await
                .expect("the second address answers");
            let crate::network::Outcome::Done(answer) = outcome else {
                panic!("no question to ask about loopback");
            };
            assert_eq!(answer.response.status, 200);
            use base64::Engine;
            let body = base64::engine::general_purpose::STANDARD
                .decode(answer.response.body_base64.expect("a small body"))
                .expect("base64");
            assert_eq!(body, b"ok");
            assert_eq!(taken.load(Ordering::SeqCst), 1);
        });
    }

    /// Every name as a fake-IP DNS proxy answers it, except the ones a test
    /// names on purpose.
    struct FakeIpDns;

    impl crate::network::Resolver for FakeIpDns {
        fn resolve(&self, host: String, _port: u16) -> BoxFuture<'static, Result<Vec<IpAddr>>> {
            let address = match host.as_str() {
                "below.example.com" => "198.17.255.255",
                "above.example.com" => "198.20.0.0",
                "lan.example.com" => "192.168.1.4",
                "home.example.com" => "127.0.0.1",
                "ula.example.com" => "fd00::1",
                "fake6.example.com" => "fc00::41",
                "past6.example.com" => "fc00:4000::1",
                _ => "198.18.0.65",
            };
            let address: IpAddr = address.parse().expect("a test address");
            Box::pin(async move { Ok(vec![address]) })
        }
    }

    /// A transport that only writes down what it was handed.
    #[derive(Default)]
    struct Noting(std::sync::Mutex<Vec<ConnectPlan>>);

    impl Transport for Noting {
        fn send(&self, plan: ConnectPlan) -> BoxFuture<'static, Result<Served>> {
            self.0.lock().expect("plans").push(plan);
            Box::pin(async { Err(anyhow!("noted, not sent")) })
        }
    }

    /// Behind mihomo/Clash/sing-box in fake-IP mode a public name resolves into
    /// 198.18.0.0/15 (or fc00::/18), and the gate lets it through with that
    /// address pinned; the edges of that range, a written address in it, and
    /// every LAN answer are still refused before anything is sent.
    #[test]
    fn a_name_in_a_fake_ip_pool_passes_the_gate_and_nothing_else_does() {
        use yapfast_plugin_api::capability::{Capability, Permissions};
        let folder = tempfile::tempdir().expect("a folder");
        let grants = Arc::new(
            crate::grants::Grants::load(folder.path().join("grants.json")).expect("grants"),
        );
        let noting = Arc::new(Noting::default());
        let gate =
            crate::network::NetworkGate::new(grants, noting.clone(), folder.path().join("scratch"))
                .with_resolver(Arc::new(FakeIpDns));
        let plugin = yapfast_plugin_api::PluginId::parse("com.example.cover").expect("an id");
        // `net.any`, allowed: no host is listed or asked about, so what decides
        // is the address check alone.
        gate.declare(
            &plugin,
            Permissions {
                capabilities: vec![Capability::NetAny],
                ..Permissions::default()
            },
        );
        let fetch = |url: &str| {
            let request = yapfast_plugin_api::call::HttpRequest::get(url.to_owned());
            runtime().block_on(gate.fetch_reaching(&plugin, request, 0, true))
        };
        for (url, address) in [
            ("https://i.scdn.co/image/ab67", "198.18.0.65"),
            ("https://fake6.example.com/", "fc00::41"),
        ] {
            let before = noting.0.lock().expect("plans").len();
            let error = fetch(url).expect_err("the noting transport fails every send");
            assert!(
                !error.to_string().contains("refused"),
                "{url} was refused: {error}"
            );
            let plans = noting.0.lock().expect("plans");
            assert_eq!(plans.len(), before + 1, "{url} was never handed over");
            let address: IpAddr = address.parse().expect("a test address");
            assert_eq!(plans[before].addresses, vec![address], "{url} isn't pinned");
        }
        // Just outside 198.18.0.0/15 is ordinary public space: the gate never
        // refused it, and the fake-IP rule doesn't reach it either.
        for (text, url) in [
            ("198.17.255.255", "https://below.example.com/"),
            ("198.20.0.0", "https://above.example.com/"),
        ] {
            let address: IpAddr = text.parse().expect("a test address");
            assert!(!crate::network::is_fake_ip(address), "{text}");
            assert_eq!(crate::network::address_problem(address), None, "{text}");
            let before = noting.0.lock().expect("plans").len();
            let _ = fetch(url);
            let plans = noting.0.lock().expect("plans");
            assert_eq!(plans[before].addresses, vec![address], "{url}");
        }
        for (url, why) in [
            ("https://lan.example.com/", "is on a private network"),
            ("https://home.example.com/", "loopback"),
            ("https://ula.example.com/", "is on a private network"),
            ("https://past6.example.com/", "is on a private network"),
            ("https://198.18.0.65/", "benchmarking"),
            ("https://[fc00::41]/", "is on a private network"),
        ] {
            let before = noting.0.lock().expect("plans").len();
            let error = fetch(url).expect_err("refused before anything is sent");
            let plans = noting.0.lock().expect("plans").len();
            let error = error.to_string();
            assert!(error.contains("refused"), "{url}: {error}");
            assert!(error.contains(why), "{url}: {error}");
            assert_eq!(plans, before, "{url} was handed to the transport");
        }
    }
}
