//! Opening WebSockets to Discord: linking, the gateway and voice. They trust
//! the certificates the system trusts, as HTTPS requests do, so a CA added
//! for a reverse proxy works for both, and go through the proxy set in
//! Settings → Advanced → Network, as HTTPS requests do ([`crate::net`]).

use std::sync::{Arc, OnceLock};

use rustls::ClientConfig;
use rustls_platform_verifier::ConfigVerifierExt;
use tokio::net::TcpStream;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, client_async_tls_with_config,
    connect_async_tls_with_config,
    tungstenite::{self, client::IntoClientRequest, error::TlsError, handshake::client::Response},
};

/// Opens a WebSocket to `request`.
pub(crate) async fn connect(
    request: impl IntoClientRequest + Unpin,
) -> Result<(WebSocketStream<MaybeTlsStream<TcpStream>>, Response), Box<tungstenite::Error>> {
    let connector = Connector::Rustls(
        config().map_err(|error| tungstenite::Error::Tls(TlsError::Rustls(Box::new(error))))?,
    );
    let Some(proxy) = crate::net::proxy() else {
        return connect_async_tls_with_config(request, None, false, Some(connector))
            .await
            .map_err(Box::new);
    };
    let request = request.into_client_request().map_err(Box::new)?;
    let uri = request.uri();
    let host = uri.host().unwrap_or_default().to_owned();
    let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("ws") {
        80
    } else {
        443
    });
    let stream = proxy.tunnel(&host, port).await.map_err(|error| {
        Box::new(tungstenite::Error::Io(std::io::Error::other(format!(
            "{error:#}"
        ))))
    })?;
    client_async_tls_with_config(request, stream, None, Some(connector))
        .await
        .map_err(Box::new)
}

/// The one TLS setup every socket shares: on Linux, making it reads and parses
/// the system's certificates. Without one, every reconnect would.
fn config() -> Result<Arc<ClientConfig>, rustls::Error> {
    static CONFIG: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    if let Some(config) = CONFIG.get() {
        return Ok(config.clone());
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let config = Arc::new(ClientConfig::with_platform_verifier()?);
    Ok(CONFIG.get_or_init(|| config).clone())
}
