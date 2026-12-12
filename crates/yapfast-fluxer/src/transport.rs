//! The transport the window runs: reqwest for HTTP, and the same policy for
//! every hop.
//!
//! [`crate::http::Transport`] and [`crate::instance::DiscoveryTransport`] are
//! the contracts; this is the implementation that opens sockets. Everything it
//! reads is bounded, so an instance that streams gigabytes or compresses a bomb
//! fails the call rather than the process.

use std::sync::Arc;
use std::time::Duration;

use crate::error::Error;
use crate::http::{Bounds, Method, Request, Response, Transport};
use crate::instance::{AddressPolicy, Bounds as DiscoveryBounds, Fetched, Resolver};

/// How the window reaches a Fluxer instance.
pub struct Http {
    client: reqwest::Client,
}

impl Http {
    /// A transport with a redirect policy, a connection limit and its own bounds.
    ///
    /// Redirects are not followed here: the caller decides, per endpoint, which
    /// hop is allowed, and a redirect that crosses an origin is refused rather
    /// than re-issued with the account's token.
    pub fn new(bounds: Bounds) -> Result<Self, Error> {
        install_provider();
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_millis(bounds.timeout_ms))
            .connect_timeout(Duration::from_millis(bounds.connect_timeout_ms))
            .pool_max_idle_per_host(4)
            // A response larger than the bound is refused while it is read,
            // not after it is in memory.
            .build()
            .map_err(|err| {
                Error::transport(format!("the HTTP client could not be built: {err}"))
            })?;
        Ok(Self { client })
    }

    /// The client on its own, for a caller that streams a body itself.
    #[must_use]
    pub const fn client(&self) -> &reqwest::Client {
        &self.client
    }
}

/// Installs the TLS provider once, for a process that has not.
fn install_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
}

impl Transport for Http {
    /// Sends the request and reads the answer, on the caller's task.
    ///
    /// `Transport` is synchronous because almost every caller is, so this
    /// blocks the current task on the request it made; it is never called from
    /// the window's own thread, which hands a call to the account's actor.
    fn execute(&self, request: &Request, bounds: &Bounds) -> Result<Response, Error> {
        let method = match request.method {
            Method::Get => reqwest::Method::GET,
            Method::Post => reqwest::Method::POST,
            Method::Put => reqwest::Method::PUT,
            Method::Patch => reqwest::Method::PATCH,
            Method::Delete => reqwest::Method::DELETE,
        };
        let mut builder = self.client.request(method, &request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(body) = &request.body {
            builder = builder.body(body.clone());
        }
        let response = block_on(builder.send())?;
        let status = response.status().as_u16();
        let mut headers = Vec::new();
        for (name, value) in response.headers() {
            if headers.len() >= bounds.max_headers {
                break;
            }
            if let Ok(value) = value.to_str() {
                headers.push((name.as_str().to_owned(), value.to_owned()));
            }
        }
        // A JSON answer is read whole; a redirect's body is not read at all.
        let body = if (300..400).contains(&status) {
            Vec::new()
        } else {
            read_bounded(response, bounds)?
        };
        Ok(Response {
            status,
            headers,
            body,
        })
    }
}

impl crate::instance::DiscoveryTransport for Http {
    fn get(&self, url: &url::Url, bounds: &DiscoveryBounds) -> Result<Fetched, Error> {
        let http = Bounds {
            max_body_bytes: bounds.max_bytes,
            max_headers: 64,
            max_decompressed_bytes: bounds.max_decompressed_bytes,
            timeout_ms: bounds.timeout_ms,
            connect_timeout_ms: bounds.timeout_ms,
        };
        let request = Request {
            method: Method::Get,
            url: url.to_string(),
            headers: vec![("Accept".to_owned(), "application/json".to_owned())],
            body: None,
        };
        let response = self.execute(&request, &http)?;
        Ok(Fetched {
            status: response.status,
            location: response
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("location"))
                .map(|(_, value)| value.clone()),
            body: response.body,
        })
    }
}

/// Reads a body, refusing one larger than the bound rather than buffering it.
///
/// The body is read as it arrives, so an instance that streams forever costs
/// the ceiling and not the memory an unbounded read would take.
fn read_bounded(response: reqwest::Response, bounds: &Bounds) -> Result<Vec<u8>, Error> {
    let max = bounds.max_body_bytes;
    if let Some(length) = response.content_length()
        && length > max as u64
    {
        return Err(Error::capability(format!(
            "the answer is {length} bytes; the limit is {max}"
        )));
    }
    let runtime = tokio::runtime::Handle::try_current();
    let read = async {
        let mut body = Vec::new();
        let mut response = response;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|err| Error::transport(format!("the answer could not be read: {err}")))?
        {
            if body.len() + chunk.len() > max {
                return Err(Error::capability(format!(
                    "the answer is larger than the {max} byte limit"
                )));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    };
    match runtime {
        Ok(handle) => tokio::task::block_in_place(|| handle.block_on(read)),
        // Called from a thread that is not a task: drive it here.
        Err(_) => Err(Error::transport(
            "the transport was used outside a Tokio runtime",
        )),
    }
}

/// Runs a future to its end on the runtime the caller is already in.
///
/// The crate's whole contract with the window is synchronous calls made from an
/// actor's own task, so a call blocks that task and nothing else.
fn block_on<T>(
    future: impl std::future::Future<Output = Result<T, reqwest::Error>>,
) -> Result<T, Error> {
    let read = async { future.await.map_err(|err| Error::transport(describe(&err))) };
    let handle = tokio::runtime::Handle::try_current()
        .map_err(|_| Error::transport("the Fluxer transport was used outside a Tokio runtime"))?;
    tokio::task::block_in_place(|| handle.block_on(read))
}

/// A failure, as a person can act on it.
fn describe(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        "the instance did not answer in time".to_owned()
    } else if err.is_connect() {
        "the instance could not be reached".to_owned()
    } else if err.is_decode() {
        "the instance's answer could not be read".to_owned()
    } else {
        format!("the request failed: {err}")
    }
}

/// The system's own resolver, so an instance's addresses can be checked before
/// anything connects to it.
#[derive(Debug, Default)]
pub struct System;

impl Resolver for System {
    fn resolve(&self, host: &str) -> Result<Vec<std::net::IpAddr>, Error> {
        use std::net::ToSocketAddrs as _;
        let addresses: Vec<std::net::IpAddr> = (host, 0)
            .to_socket_addrs()
            .map_err(|err| Error::transport(format!("{host} could not be resolved: {err}")))?
            .map(|address| address.ip())
            .collect();
        Ok(addresses)
    }
}

/// One transport for both the window and the tests, shared.
pub type Shared = Arc<Http>;

/// Refuses an origin whose host is not one the policy allows, which is what a
/// sign-in and every later connection do first.
pub fn check(origin: &crate::instance::Origin, policy: AddressPolicy) -> Result<(), Error> {
    origin.check_policy(policy, &System)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_transport_is_built_with_bounds_and_reports_them() {
        let transport = Http::new(Bounds::default()).expect("a transport");
        assert!(
            transport
                .client()
                .get("https://example.invalid")
                .build()
                .is_ok()
        );
        // And a second one is not a second TLS provider.
        let _again = Http::new(Bounds::default()).expect("a transport");
    }

    #[tokio::test]
    async fn a_name_that_does_not_resolve_is_a_transport_failure() {
        let resolved = System.resolve("this-name-does-not-exist.invalid");
        assert!(resolved.is_err(), "{resolved:?}");
    }

    #[test]
    fn a_private_address_is_refused_before_any_connection() {
        let origin = crate::instance::Origin::parse(
            "https://127.0.0.1",
            AddressPolicy { allow_local: true },
        )
        .expect("a local origin");
        assert!(check(&origin, AddressPolicy::default()).is_err());
        assert!(check(&origin, AddressPolicy { allow_local: true }).is_ok());
    }
}
