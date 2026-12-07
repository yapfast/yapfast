//! Settings → Advanced → Network: Discord's connections through a proxy,
//! and packets before a call's address discovery.

use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use yapfast_discord::net::{self, Prime, Proxy};

use super::*;

/// A SOCKS5 proxy without a login, as `ssh -D` makes one, that tunnels
/// anywhere and counts the tunnels it opened.
async fn counting_socks5() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    let tunnels = Arc::new(AtomicUsize::new(0));
    let counted = tunnels.clone();
    tokio::spawn(async move {
        loop {
            let (mut client, _) = listener.accept().await.unwrap();
            let counted = counted.clone();
            tokio::spawn(async move {
                let mut greeting = [0u8; 2];
                client.read_exact(&mut greeting).await?;
                let mut methods = vec![0u8; usize::from(greeting[1])];
                client.read_exact(&mut methods).await?;
                client.write_all(&[5, 0]).await?;
                let mut request = [0u8; 4];
                client.read_exact(&mut request).await?;
                let host = match request[3] {
                    1 => {
                        let mut ip = [0u8; 4];
                        client.read_exact(&mut ip).await?;
                        std::net::Ipv4Addr::from(ip).to_string()
                    }
                    3 => {
                        let length = client.read_u8().await?;
                        let mut name = vec![0u8; usize::from(length)];
                        client.read_exact(&mut name).await?;
                        String::from_utf8_lossy(&name).into_owned()
                    }
                    _ => return Ok::<_, std::io::Error>(()),
                };
                let port = client.read_u16().await?;
                let mut server = TcpStream::connect((host.as_str(), port)).await?;
                client.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).await?;
                counted.fetch_add(1, Ordering::Relaxed);
                tokio::io::copy_bidirectional(&mut client, &mut server)
                    .await
                    .ok();
                Ok(())
            });
        }
    });
    (format!("socks5h://{at}"), tunnels)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "starts testing/fake_discord.ts with bun; run scripts/test-fake-discord"]
async fn connects_through_a_proxy_and_primes_voice() {
    let (proxy, tunnels) = counting_socks5().await;
    net::set_proxy(Some(Proxy::parse(&proxy).unwrap()));
    net::set_prime(Some(Prime::drover()));
    let Fixture {
        _fake,
        discord,
        server,
        guild,
        lounge,
        ..
    } = Fixture::start("connects_through_a_proxy_and_primes_voice").await;
    // Linking, the gateway and the requests after it went through the
    // proxy: the gateway is a tunnel of its own beside the HTTPS ones.
    let before_voice = tunnels.load(Ordering::Relaxed);
    assert!(before_voice >= 2, "{before_voice} tunnels");
    let assigned = discord.join(&guild, &lounge).await.unwrap();
    let _call = timeout(
        WAIT,
        Call::connect(&assigned, &guild, &lounge, Arc::new(Quiet)),
    )
    .await
    .expect("timed out connecting to voice")
    .unwrap();
    // The voice gateway too, and Drover's two packets came before the
    // call's address discovery, which the voice server still answered.
    assert!(tunnels.load(Ordering::Relaxed) > before_voice);
    let primes: Vec<String> =
        serde_json::from_str(&control(server, "GET", "/_control/voice-primes", "")).unwrap();
    assert_eq!(primes[..3], ["00", "01", "discovery"], "{primes:?}");
    net::set_prime(None);
    net::set_proxy(None);
}
