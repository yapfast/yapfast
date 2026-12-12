//! The Gateway's socket: a WebSocket that hands over frames, one message at a
//! time, and closes when it is told to.
//!
//! [`super::Socket`] is the contract, and this is the implementation that opens
//! a connection. It is deliberately small: the session's rules — hello,
//! heartbeats, resume — live in [`super::session`], and this only moves bytes.

use std::time::Duration;

use futures_util::SinkExt as _;
use futures_util::stream::{SplitSink, SplitStream, StreamExt as _};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;

use super::Bounds;
use crate::error::Error;

/// One connection to a Fluxer Gateway.
pub struct WebSocket {
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
}

impl WebSocket {
    /// Opens `url`, which is the discovered Gateway with its query.
    ///
    /// The TLS provider is installed here as well, since a Gateway may be the
    /// first thing a process uses.
    pub async fn connect(url: &str, bounds: &Bounds) -> Result<Self, Error> {
        let config = tls_config()?;
        let request = url
            .parse::<tokio_tungstenite::tungstenite::http::Uri>()
            .map_err(|err| Error::validation(format!("not a Gateway URL: {err}")))?
            .into_client_request()
            .map_err(|err| Error::validation(format!("not a Gateway URL: {err}")))?;
        let connector = tokio_tungstenite::Connector::Rustls(config);
        let (socket, _) = tokio::time::timeout(
            Duration::from_millis(bounds.timeout_ms),
            tokio_tungstenite::connect_async_tls_with_config(request, None, false, Some(connector)),
        )
        .await
        .map_err(|_| Error::transport("the Gateway did not answer in time"))?
        .map_err(|err| Error::transport(format!("the Gateway could not be opened: {err}")))?;
        Ok(Self { socket })
    }

    /// Sends one framed message.
    pub async fn send_frame(&mut self, frame: &[u8]) -> Result<(), Error> {
        self.socket
            .send(Message::Binary(frame.to_vec().into()))
            .await
            .map_err(|err| Error::transport(format!("the Gateway could not be written: {err}")))
    }

    /// Reads the next message, or `None` once the connection closed.
    pub async fn recv_frame(&mut self, bounds: &Bounds) -> Result<Option<Vec<u8>>, Error> {
        loop {
            let message =
                self.socket.next().await.transpose().map_err(|err| {
                    Error::transport(format!("the Gateway could not be read: {err}"))
                })?;
            match message {
                None => return Ok(None),
                Some(Message::Binary(bytes)) => {
                    if bytes.len() > bounds.max_frame_bytes {
                        return Err(Error::ability_frame(bounds.max_frame_bytes));
                    }
                    return Ok(Some(bytes.to_vec()));
                }
                Some(Message::Text(text)) => {
                    let text = text.as_str().as_bytes().to_vec();
                    if text.len() > bounds.max_frame_bytes {
                        return Err(Error::ability_frame(bounds.max_frame_bytes));
                    }
                    return Ok(Some(text));
                }
                Some(Message::Ping(payload)) => {
                    // A ping is answered at once, as the protocol says, and is
                    // not a frame the session sees.
                    self.socket
                        .send(Message::Pong(payload))
                        .await
                        .map_err(|err| {
                            Error::transport(format!("the Gateway could not be written: {err}"))
                        })?;
                }
                Some(Message::Close(_)) => return Ok(None),
                Some(Message::Pong(_) | Message::Frame(_)) => {}
            }
        }
    }

    /// Splits the connection into a reader and a writer, so one task may await
    /// a frame while another writes beside it.
    ///
    /// This is what an actor with its own `select!` needs: the read future holds
    /// only the reading half, and a command written from another branch of the
    /// selection does not have to wait for a read that will never finish.
    pub fn split(self) -> (Writer, Reader) {
        let (writing, reading) = self.socket.split();
        (
            Writer {
                sink: Some(writing),
            },
            Reader { stream: reading },
        )
    }

    /// Closes the connection, saying why.
    pub async fn close(&mut self) -> Result<(), Error> {
        self.socket
            .close(None)
            .await
            .map_err(|err| Error::transport(format!("the Gateway could not be closed: {err}")))
    }
}

/// The writing half of a split connection, which commands go out through.
pub struct Writer {
    sink: Option<
        SplitSink<
            tokio_tungstenite::WebSocketStream<
                tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
            >,
            Message,
        >,
    >,
}

impl Writer {
    /// Takes the next frame, which the runtime flushes.
    ///
    /// A frame that cannot be buffered at once is refused rather than waited
    /// for: the caller is a synchronous worker that must never block.
    pub fn send(&mut self, frame: &[u8]) -> Result<(), Error> {
        use futures_util::FutureExt as _;
        use futures_util::SinkExt as _;
        let Some(sink) = self.sink.as_mut() else {
            return Err(Error::transport("the Gateway has closed"));
        };
        futures_util::future::poll_immediate(sink.send(Message::Binary(frame.to_vec().into())))
            .now_or_never()
            .flatten()
            .transpose()
            .map_err(|err| Error::transport(format!("the Gateway could not be written: {err}")))?;
        Ok(())
    }
}

/// The reading half of a split connection.
pub struct Reader {
    stream: SplitStream<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
    >,
}

impl Reader {
    /// The next frame, or how the connection closed.
    pub async fn read(&mut self, bounds: &Bounds) -> Result<Read, Error> {
        read_frame(&mut self.stream, bounds).await
    }
}

/// What a read off the reading half got.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// A frame.
    Frame(Vec<u8>),
    /// The connection closed, with the code the instance gave, if any.
    Closed(Option<u16>),
}

/// Reads the next frame from a split connection's reading half.
///
/// This is [`WebSocket::recv_frame`] for an actor that awaits its socket in a
/// `select!` beside its own commands: the half is held by the read future
/// alone, so nothing else borrows it.
pub async fn read_frame(
    reading: &mut SplitStream<
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
    >,
    bounds: &Bounds,
) -> Result<Read, Error> {
    loop {
        let message = reading
            .next()
            .await
            .transpose()
            .map_err(|err| Error::transport(format!("the Gateway could not be read: {err}")))?;
        match message {
            None => return Ok(Read::Closed(None)),
            Some(Message::Binary(bytes)) => {
                if bytes.len() > bounds.max_frame_bytes {
                    return Err(Error::ability_frame(bounds.max_frame_bytes));
                }
                return Ok(Read::Frame(bytes.to_vec()));
            }
            Some(Message::Text(text)) => {
                let text = text.as_str().as_bytes().to_vec();
                if text.len() > bounds.max_frame_bytes {
                    return Err(Error::ability_frame(bounds.max_frame_bytes));
                }
                return Ok(Read::Frame(text));
            }
            // A close ends the read, and its code says what comes next; a ping
            // is answered by the connection's own layer.
            Some(Message::Close(frame)) => {
                return Ok(Read::Closed(frame.map(|frame| u16::from(frame.code))));
            }
            Some(_) => {}
        }
    }
}

/// The one TLS setup every socket shares: the certificates the system trusts,
/// as HTTPS requests do, so a CA added for a reverse proxy works for both.
///
/// It is made once: on Linux, making it reads and parses the system's
/// certificates, and a reconnect must not do that again.
fn tls_config() -> Result<std::sync::Arc<rustls::ClientConfig>, Error> {
    use rustls_platform_verifier::ConfigVerifierExt as _;
    use std::sync::{Arc, OnceLock};
    static CONFIG: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    if let Some(config) = CONFIG.get() {
        return Ok(config.clone());
    }
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let config = Arc::new(
        rustls::ClientConfig::with_platform_verifier().map_err(|err| {
            Error::transport(format!(
                "the system's TLS certificates could not be read: {err}"
            ))
        })?,
    );
    Ok(CONFIG.get_or_init(|| config).clone())
}

/// A canned connection, for a test that wants to look like one.
///
/// It answers with what it was given, in order, and records what it was sent,
/// which is enough to prove a session's rules without a server.
#[derive(Debug, Default)]
pub struct Canned {
    answers: std::collections::VecDeque<Option<Vec<u8>>>,
    sent: Vec<Vec<u8>>,
}

impl Canned {
    /// A connection that answers with `answers`, `None` ending it.
    #[must_use]
    pub fn new(answers: impl IntoIterator<Item = Option<Vec<u8>>>) -> Self {
        Self {
            answers: answers.into_iter().collect(),
            sent: Vec::new(),
        }
    }

    /// What was sent, in order.
    #[must_use]
    pub fn sent(&self) -> &[Vec<u8>] {
        &self.sent
    }
}

impl super::Socket for Canned {
    fn send(&mut self, frame: &[u8]) -> Result<(), Error> {
        self.sent.push(frame.to_vec());
        Ok(())
    }

    fn recv(&mut self) -> Result<Option<Vec<u8>>, Error> {
        Ok(self.answers.pop_front().flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::Socket as _;

    #[test]
    fn a_canned_connection_hands_out_what_it_was_given_and_records_what_it_was_sent() {
        let mut socket = Canned::new([
            Some(br#"{"op":10,"d":{"heartbeat_interval":1000}}"#.to_vec()),
            Some(br#"{"op":11}"#.to_vec()),
        ]);
        assert_eq!(
            socket.recv().expect("a frame").as_deref(),
            Some(br#"{"op":10,"d":{"heartbeat_interval":1000}}"#.as_slice())
        );
        socket.send(br#"{"op":1,"d":null}"#).expect("sent");
        assert_eq!(
            socket.recv().expect("a frame").as_deref(),
            Some(br#"{"op":11}"#.as_slice())
        );
        // And then the line ends.
        assert_eq!(socket.recv().expect("nothing"), None);
        assert_eq!(socket.sent().len(), 1);
        assert_eq!(socket.sent()[0], br#"{"op":1,"d":null}"#);
    }

    #[tokio::test]
    async fn a_gateway_that_is_not_there_is_a_transport_failure_rather_than_a_hang() {
        let bounds = Bounds {
            timeout_ms: 500,
            ..Bounds::default()
        };
        // Port 1 is not a Gateway: the connection is refused, not waited on.
        let error = WebSocket::connect("ws://127.0.0.1:1/gateway", &bounds).await;
        assert!(error.is_err());
    }

    #[test]
    fn a_url_that_is_not_one_is_refused_before_a_connection() {
        let bounds = Bounds {
            timeout_ms: 100,
            ..Bounds::default()
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let error = runtime.block_on(WebSocket::connect("not a url", &bounds));
        assert!(error.is_err());
    }
}
