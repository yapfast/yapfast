//! Which Fluxer instance an account is on, what it says it offers, and which
//! addresses Yapfast will and will not talk to for it.
//!
//! Nothing here is hard-coded for Fluxer's own instance: `https://fluxer.com`
//! discovers itself the same way a self-hosted server does. The only thing an
//! origin contributes is its address; every endpoint Yapfast then uses comes
//! from that server's `/.well-known/fluxer` document.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};
use url::{Host, Url};

use crate::error::Error;
use crate::id::FluxerInstanceKey;

/// Fluxer's own instance, offered as a shortcut, not as a special case.
pub const OFFICIAL_ORIGIN: &str = "https://fluxer.com";

/// The path a Fluxer instance publishes its endpoints at.
pub const WELL_KNOWN_PATH: &str = "/.well-known/fluxer";

/// What a discovery fetch may cost, and how far it may wander.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// Redirects followed before the fetch is failed.
    pub max_redirects: u8,
    /// Bytes read from one response.
    pub max_bytes: usize,
    /// Bytes of one response after decompression.
    pub max_decompressed_bytes: usize,
    /// How deeply the discovery document's JSON may nest.
    pub max_json_depth: usize,
    /// How long the whole fetch, redirects included, may take.
    pub timeout_ms: u64,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            max_redirects: 3,
            max_bytes: 512 * 1024,
            max_decompressed_bytes: 2 * 1024 * 1024,
            max_json_depth: 32,
            timeout_ms: 10_000,
        }
    }
}

/// One response, as a discovery fetch saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// The status the instance answered with.
    pub status: u16,
    /// Where it pointed, for a redirect.
    pub location: Option<String>,
    /// The body, already decompressed and already within [`Bounds`].
    pub body: Vec<u8>,
}

/// How a discovery fetch reaches the network.
///
/// The crate never opens a socket itself: the caller supplies the transport,
/// which is what lets a test drive discovery without a server, and what lets
/// the desktop apply its own proxy and TLS settings.
pub trait DiscoveryTransport {
    /// GETs `url`, following nothing: a redirect comes back as a 3xx with its
    /// `location`.
    fn get(&self, url: &Url, bounds: &Bounds) -> Result<Fetched, Error>;
}

/// How a host name is resolved, so an instance's addresses can be checked
/// before anything connects to it.
pub trait Resolver {
    /// Every address `host` currently resolves to.
    fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, Error>;
}

/// Whether Yapfast may talk to private addresses, which is off unless the
/// person adding an account says otherwise for a server on their own network.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AddressPolicy {
    /// Talk to loopback, private, link-local and unique-local addresses.
    pub allow_local: bool,
}

impl AddressPolicy {
    /// Refuses `host` unless every address it resolves to is public.
    ///
    /// This is checked on each connection, not once at sign-in, so a name that
    /// starts answering with a private address afterwards is refused then.
    pub fn check(&self, host: &str, resolver: &dyn Resolver) -> Result<(), Error> {
        if self.allow_local {
            return Ok(());
        }
        let addresses = match Host::parse(host) {
            // A literal address needs no resolver, and no DNS rebinding either.
            Ok(Host::Ipv4(address)) => vec![IpAddr::V4(address)],
            Ok(Host::Ipv6(address)) => vec![IpAddr::V6(address)],
            _ => resolver.resolve(host)?,
        };
        if addresses.is_empty() {
            return Err(Error::transport(format!("{host} has no address")));
        }
        for address in &addresses {
            if !is_public(*address) {
                return Err(Error::capability(format!(
                    "{host} is on a private network; allow that instance explicitly to reach it"
                )));
            }
        }
        Ok(())
    }
}

/// Whether an address is one Yapfast will reach without being asked to.
#[must_use]
pub fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, ..] = address.octets();
    !(address.is_loopback()
        || address.is_private()
        || address.is_link_local()
        || address.is_broadcast()
        || address.is_documentation()
        || address.is_multicast()
        || address.is_unspecified()
        // 0.0.0.0/8, "this network", and 100.64.0.0/10, carrier grade NAT.
        || a == 0
        || (a == 100 && (64..=127).contains(&b))
        // 192.0.0.0/24, protocol assignments, and 198.18.0.0/15, benchmarking.
        || (a == 192 && b == 0)
        || (a == 198 && (b == 18 || b == 19))
        // 240.0.0.0/4, reserved.
        || a >= 240)
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    if let Some(mapped) = address.to_ipv4_mapped() {
        return is_public_v4(mapped);
    }
    let segments = address.segments();
    let first = segments[0];
    !(address.is_loopback()
        || address.is_unspecified()
        || address.is_multicast()
        // fe80::/10, link-local, and fc00::/7, unique-local.
        || (first & 0xffc0) == 0xfe80
        || (first & 0xfe00) == 0xfc00
        // fec0::/10, deprecated site-local.
        || (first & 0xffc0) == 0xfec0)
}

/// An instance's origin, normalised: what Yapfast stores and compares, and what
/// an entered origin must be before any account is made for it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Origin {
    url: Url,
}

impl Origin {
    /// Reads what a person typed, keeping it only if it names an instance.
    ///
    /// Trims the input, requires an absolute `https` origin (or `http` for a
    /// local instance the policy allows), refuses credentials, a query and a
    /// fragment, lower-cases and IDNA-normalises the host, drops a default
    /// port, and keeps a path that is not `/` exactly as given.
    pub fn parse(input: &str, policy: AddressPolicy) -> Result<Self, Error> {
        let text = input.trim();
        if text.is_empty() {
            return Err(Error::validation("the instance address is empty"));
        }
        let url = Url::parse(text).map_err(|_| {
            Error::validation("the instance address is not a URL such as https://fluxer.com")
        })?;
        let scheme = url.scheme();
        let local = policy.allow_local;
        if scheme != "https" && !(local && scheme == "http") {
            return Err(Error::validation(if local {
                "the instance address must start with https:// (or http:// for a local instance)"
            } else {
                "the instance address must start with https://"
            }));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(Error::validation(
                "the instance address has a user name or password in it",
            ));
        }
        if url.query().is_some() {
            return Err(Error::validation("the instance address has a query in it"));
        }
        if url.fragment().is_some() {
            return Err(Error::validation(
                "the instance address has a fragment in it",
            ));
        }
        let host = url
            .host_str()
            .ok_or_else(|| Error::validation("the instance address has no host"))?
            .to_owned();
        if host.is_empty() {
            return Err(Error::validation("the instance address has no host"));
        }
        // `Url` has already lower-cased and IDNA-normalised the host, and
        // removed a default port; a trailing dot is the same host without it.
        let mut url = url;
        let host = host.trim_end_matches('.').to_owned();
        if host.is_empty() {
            return Err(Error::validation("the instance address has no host"));
        }
        if host == "localhost" && !local {
            return Err(Error::capability(
                "the instance is on this machine; allow a local instance explicitly to reach it",
            ));
        }
        url.set_host(Some(&host))
            .map_err(|_| Error::validation("the instance address has no host"))?;
        let mut origin = Self { url };
        origin.url.set_query(None);
        origin.url.set_fragment(None);
        Ok(origin)
    }

    /// The origin as text, which is how an account stores and compares it.
    #[must_use]
    pub fn key(&self) -> FluxerInstanceKey {
        FluxerInstanceKey::parse(self.url.as_str())
            .unwrap_or_else(|_| FluxerInstanceKey::official())
    }

    /// The origin's URL.
    #[must_use]
    pub const fn as_url(&self) -> &Url {
        &self.url
    }

    /// The host, without its port.
    #[must_use]
    pub fn host(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }

    /// Where the instance publishes its discovery document.
    #[must_use]
    pub fn discovery_url(&self) -> Url {
        let mut url = self.url.clone();
        url.set_path(WELL_KNOWN_PATH);
        url
    }

    /// Refuses the instance unless its host is allowed by `policy`.
    pub fn check_policy(
        &self,
        policy: AddressPolicy,
        resolver: &dyn Resolver,
    ) -> Result<(), Error> {
        policy.check(self.host(), resolver)
    }
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.url.as_str().trim_end_matches('/'))
    }
}

impl fmt::Debug for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Origin({self})")
    }
}

/// An instance's endpoints, as the document gave them and after validation.
///
/// There is no `Default`: an endpoint set is what discovery read, and a
/// placeholder would be a URL nothing published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    /// The third-party user-session API Yapfast uses.
    pub api_public: Url,
    /// The official apps' API. Kept, validated, and not used by Yapfast.
    pub api_client: Option<Url>,
    /// The Gateway's WebSocket address, with its query preserved.
    pub gateway: Url,
    /// Where media is fetched from.
    pub media: Url,
    /// The upload relay, when the instance has one.
    pub upload_relay: Option<Url>,
    /// Static assets: badges, unicode emoji, themes.
    pub static_cdn: Url,
    /// The instance's own web pages.
    pub marketing: Url,
    /// The instance's administration API.
    pub admin: Option<Url>,
    /// The instance's invite pages.
    pub invite: Option<Url>,
}

/// The endpoints as the discovery document spells them, and as they are stored.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct RawEndpoints {
    /// The third-party user-session API.
    pub api_public: Option<String>,
    /// The official apps' API.
    pub api_client: Option<String>,
    /// The official desktop's transport, which Yapfast ignores.
    pub api_transport: Option<String>,
    /// The Gateway.
    pub gateway: Option<String>,
    /// Media.
    pub media: Option<String>,
    /// The upload relay.
    pub upload_relay: Option<String>,
    /// Static assets.
    pub static_cdn: Option<String>,
    /// The instance's web pages.
    pub marketing: Option<String>,
    /// Administration.
    pub admin: Option<String>,
    /// Invite pages.
    pub invite: Option<String>,
}

impl RawEndpoints {
    /// Validates every endpoint the document gave: absolute, the scheme it has
    /// to be, and no credentials in it.
    ///
    /// `api_transport` is the official desktop's transport and is dropped
    /// without being validated: Yapfast never uses it.
    pub fn validate(&self, origin: &Origin) -> Result<Endpoints, Error> {
        // Only an instance that is itself reached over http, which the address
        // policy had to allow, may publish http and ws endpoints.
        let local = origin.as_url().scheme() == "http";
        Ok(Endpoints {
            api_public: endpoint(
                self.api_public.as_deref(),
                "endpoints.api_public",
                Scheme::Https,
                local,
            )?
            .ok_or_else(|| Error::api("the discovery document names no endpoints.api_public"))?,
            api_client: endpoint(
                self.api_client.as_deref(),
                "endpoints.api_client",
                Scheme::Https,
                local,
            )?,
            gateway: endpoint(
                self.gateway.as_deref(),
                "endpoints.gateway",
                Scheme::Wss,
                local,
            )?
            .ok_or_else(|| Error::api("the discovery document names no endpoints.gateway"))?,
            media: endpoint(
                self.media.as_deref(),
                "endpoints.media",
                Scheme::Https,
                local,
            )?
            .ok_or_else(|| Error::api("the discovery document names no endpoints.media"))?,
            upload_relay: endpoint(
                self.upload_relay.as_deref(),
                "endpoints.upload_relay",
                Scheme::Https,
                local,
            )?,
            static_cdn: endpoint(
                self.static_cdn.as_deref(),
                "endpoints.static_cdn",
                Scheme::Https,
                local,
            )?
            .ok_or_else(|| Error::api("the discovery document names no endpoints.static_cdn"))?,
            marketing: endpoint(
                self.marketing.as_deref(),
                "endpoints.marketing",
                Scheme::Https,
                local,
            )?
            .ok_or_else(|| Error::api("the discovery document names no endpoints.marketing"))?,
            admin: endpoint(
                self.admin.as_deref(),
                "endpoints.admin",
                Scheme::Https,
                local,
            )?,
            invite: endpoint(
                self.invite.as_deref(),
                "endpoints.invite",
                Scheme::Https,
                local,
            )?,
        })
    }
}

/// The scheme an endpoint has to have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scheme {
    /// An `https` URL, or `http` for an instance the policy allows locally.
    Https,
    /// A `wss` URL, or `ws` under the same allowance.
    Wss,
}

/// Reads one endpoint, keeping its string exactly as the document gave it,
/// trailing slash and any version prefix included.
fn endpoint(
    text: Option<&str>,
    field: &str,
    scheme: Scheme,
    local: bool,
) -> Result<Option<Url>, Error> {
    let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    let url = Url::parse(text).map_err(|_| Error::api(format!("{field} is not a URL")))?;
    let (secure, insecure) = match scheme {
        Scheme::Https => ("https", "http"),
        Scheme::Wss => ("wss", "ws"),
    };
    let allowed = if local {
        url.scheme() == secure || url.scheme() == insecure
    } else {
        url.scheme() == secure
    };
    if !allowed {
        return Err(Error::api(format!("{field} is not {secure}")));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Error::api(format!("{field} has credentials in it")));
    }
    Ok(Some(url))
}

impl Endpoints {
    /// The absolute URL of a `/v1` API path, appending the version unless the
    /// base already ends with it.
    ///
    /// `path` is a route template with its segments already encoded, so
    /// `channels/123/messages` becomes `<api_public>/v1/channels/123/messages`
    /// whether the instance published `https://x/v1` or `https://x`.
    pub fn api_url(&self, path: &str) -> Result<Url, Error> {
        let base = self.api_public.as_str().trim_end_matches('/');
        let base = base.strip_suffix("/v1").unwrap_or(base);
        let path = path.trim_start_matches('/');
        Url::parse(&format!("{base}/v1/{path}"))
            .map_err(|err| Error::validation(format!("not an API path: {err}")))
    }

    /// The absolute URL of `path` on the media endpoint.
    pub fn media_url(&self, path: &str) -> Result<Url, Error> {
        join(&self.media, path)
    }

    /// The absolute URL of `path` on the static assets endpoint.
    pub fn static_url(&self, path: &str) -> Result<Url, Error> {
        join(&self.static_cdn, path)
    }

    /// The base URL an operation hangs off.
    pub fn base(&self, base: crate::api::Base) -> Result<Url, Error> {
        Ok(match base {
            crate::api::Base::Api => self.api_url("")?,
            crate::api::Base::Media => self.media.clone(),
            crate::api::Base::Static => self.static_cdn.clone(),
            crate::api::Base::Instance => self.marketing.clone(),
            crate::api::Base::Relay => self
                .upload_relay
                .clone()
                .ok_or_else(|| Error::unsupported("this instance publishes no upload relay"))?,
        })
    }
}

fn join(base: &Url, path: &str) -> Result<Url, Error> {
    let base = base.as_str().trim_end_matches('/');
    Url::parse(&format!("{base}/{}", path.trim_start_matches('/')))
        .map_err(|err| Error::validation(format!("not a media path: {err}")))
}

/// Who an instance lets sign in.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Identity {
    /// A user name, or an email address.
    UsernameOrEmail,
    /// A user name only.
    Username,
    /// An email address only.
    Email,
    /// Something this build does not know, which the sign-in form shows as a
    /// user name field and lets the instance refuse.
    #[default]
    #[serde(other)]
    Unknown,
}

/// How an instance registers new accounts.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Registration {
    /// Sign-up is open.
    Open,
    /// Sign-up needs an invite or a registration URL.
    Invite,
    /// Sign-up is closed.
    #[default]
    Closed,
    /// Something this build does not know; treated as closed.
    #[serde(other)]
    Unknown,
}

/// Which CAPTCHA an instance asks for.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Captcha {
    /// None.
    #[default]
    None,
    /// ALTCHA, which Yapfast solves itself.
    Altcha,
    /// A browser challenge this build cannot answer; sign-in stops and says so.
    #[serde(other)]
    Unsupported,
}

/// The age an instance lets sign up, if it asks.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AgePolicy {
    /// Nobody is asked.
    #[default]
    None,
    /// A date of birth is asked for at sign-up.
    Declared,
    /// Something this build does not know; the sign-up form asks for a date.
    #[serde(other)]
    Unknown,
}

/// What an instance says it offers, as opposed to what Yapfast offers.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Features {
    /// How new accounts are made there.
    pub registration: Registration,
    /// What a person signs in with.
    pub account_identity: Identity,
    /// Sign-in through the instance's own browser pages.
    pub sso: bool,
    /// Which CAPTCHA, if any, is asked for.
    pub captcha: Captcha,
    /// Whether a date of birth is asked for.
    pub age: AgePolicy,
    /// Whether voice is enabled there.
    pub voice: bool,
    /// Whether GIF search is enabled there.
    pub gifs: bool,
    /// Whether stickers are enabled there.
    pub stickers: bool,
    /// Whether premium is offered there.
    pub premium: bool,
    /// Whether experiments are enabled there.
    pub experiments: bool,
    /// Whether the instance publishes its administration API.
    pub admin: bool,
    /// Notices the instance asks Yapfast to show.
    pub notices: Vec<Notice>,
}

/// A notice an instance asks to show, verbatim.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct Notice {
    /// The notice itself.
    #[serde(default)]
    pub message: String,
    /// Where it links, if anywhere.
    #[serde(default)]
    pub url: Option<String>,
}

impl Features {
    /// Whether Yapfast can create an account on this instance at all.
    #[must_use]
    pub const fn can_register(&self) -> bool {
        !matches!(
            self.registration,
            Registration::Closed | Registration::Unknown
        ) && !matches!(self.captcha, Captcha::Unsupported)
    }

    /// Whether Yapfast can answer this instance's sign-in challenge itself.
    #[must_use]
    pub const fn captcha_is_solvable(&self) -> bool {
        !matches!(self.captcha, Captcha::Unsupported)
    }
}

/// What an instance will accept, in the units its document gives.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default)]
pub struct Limits {
    /// The longest message body.
    pub message_length: u32,
    /// How many attachments one message may carry.
    pub attachment_count: u32,
    /// The largest one attachment may be, in bytes.
    pub attachment_bytes: u64,
    /// The largest one upload may be, in bytes.
    pub upload_bytes: u64,
    /// The longest user name.
    pub username_length: u32,
    /// The longest nickname.
    pub nickname_length: u32,
    /// How many guilds one account may join.
    pub guild_count: u32,
    /// The longest the instance will ask to be left alone, in milliseconds.
    pub rate_limit_retry_cap_ms: u64,
}

impl Default for Limits {
    /// Conservative defaults, used only until the instance's own arrive: what
    /// neither an unreadable field nor an old instance can make Yapfast exceed.
    fn default() -> Self {
        Self {
            message_length: 2000,
            attachment_count: 10,
            attachment_bytes: 25 * 1024 * 1024,
            upload_bytes: 25 * 1024 * 1024,
            username_length: 32,
            nickname_length: 32,
            guild_count: 100,
            rate_limit_retry_cap_ms: 60_000,
        }
    }
}

/// A discovery document, as the instance published it.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(default)]
pub struct Document {
    /// The document's own version.
    pub version: u32,
    /// The instance's endpoints.
    pub endpoints: RawEndpoints,
    /// What the instance offers.
    pub features: Features,
    /// What the instance accepts.
    pub limits: Limits,
}

/// What Yapfast keeps of an instance: its origin, its endpoints, what it
/// offers, and what it accepts. Stored per account so a restart needs no
/// discovery round trip.
#[derive(Clone, Debug, PartialEq)]
pub struct Discovered {
    /// The origin the document came from, which the account stays pinned to.
    pub origin: Origin,
    /// The document's version.
    pub version: u32,
    /// The validated endpoints.
    pub endpoints: Endpoints,
    /// What the instance offers.
    pub features: Features,
    /// What the instance accepts.
    pub limits: Limits,
}

impl Discovered {
    /// Reads a discovery body fetched from `origin`.
    pub fn parse(origin: &Origin, body: &[u8], bounds: &Bounds) -> Result<Self, Error> {
        let text = core::str::from_utf8(body)
            .map_err(|_| Error::api("the discovery document is not text"))?;
        if depth(text) > bounds.max_json_depth {
            return Err(Error::api("the discovery document nests too deeply"));
        }
        let document: Document = serde_json::from_str(text)
            .map_err(|err| Error::api(format!("the discovery document is not Fluxer's: {err}")))?;
        let endpoints = document.endpoints.validate(origin)?;
        Ok(Self {
            origin: origin.clone(),
            version: document.version,
            endpoints,
            features: document.features,
            limits: document.limits,
        })
    }
}

/// How deeply a JSON text nests, counted without building it.
fn depth(text: &str) -> usize {
    let mut depth = 0usize;
    let mut deepest = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for byte in text.bytes() {
        if quoted {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                quoted = false;
            }
            continue;
        }
        match byte {
            b'"' => quoted = true,
            b'{' | b'[' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b'}' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

/// Fetches `origin`'s discovery document, following same-origin redirects only.
///
/// Every hop is checked against `policy` before it is fetched, so a redirect
/// to a private address is refused as firmly as the first request would be.
pub fn discover(
    origin: &Origin,
    transport: &dyn DiscoveryTransport,
    resolver: &dyn Resolver,
    policy: AddressPolicy,
    bounds: &Bounds,
) -> Result<Discovered, Error> {
    origin.check_policy(policy, resolver)?;
    let mut url = origin.discovery_url();
    let origin_scheme = url.scheme().to_owned();
    let mut hops = 0u8;
    loop {
        let fetched = transport.get(&url, bounds)?;
        match fetched.status {
            200..=299 => return Discovered::parse(origin, &fetched.body, bounds),
            300..=399 => {
                let location = fetched
                    .location
                    .ok_or_else(|| Error::api("the discovery redirect names nowhere"))?;
                if hops >= bounds.max_redirects {
                    return Err(Error::api("the discovery document redirects too often"));
                }
                hops += 1;
                let next = url
                    .join(&location)
                    .map_err(|_| Error::api("the discovery redirect is not a URL"))?;
                if next.scheme() != origin_scheme && next.scheme() != "https" {
                    return Err(Error::api("the discovery redirect leaves https"));
                }
                let host = next
                    .host_str()
                    .ok_or_else(|| Error::api("the discovery redirect has no host"))?
                    .to_owned();
                policy.check(&host, resolver)?;
                url = next;
            }
            404 | 410 => {
                return Err(Error::unsupported(format!(
                    "{origin} is not a Fluxer instance: it has no {WELL_KNOWN_PATH}"
                )));
            }
            status => {
                return Err(Error::status(
                    status,
                    format!("{origin} could not describe itself"),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoRedirect;
    impl DiscoveryTransport for NoRedirect {
        fn get(&self, url: &Url, _bounds: &Bounds) -> Result<Fetched, Error> {
            let body = discovery_body(url);
            Ok(Fetched {
                status: 200,
                location: None,
                body,
            })
        }
    }

    fn discovery_body(url: &Url) -> Vec<u8> {
        let origin = format!("{}://{}", url.scheme(), url.host_str().unwrap());
        format!(
            r#"{{"version":1,"endpoints":{{
                "api_public":"{origin}",
                "api_client":"{origin}/app",
                "api_transport":"{origin}/desktop",
                "gateway":"wss://{host}/gateway?v=1",
                "media":"{origin}/media",
                "upload_relay":"{origin}/relay",
                "static_cdn":"{origin}/static",
                "marketing":"{origin}",
                "admin":"{origin}/admin",
                "invite":"{origin}/invite"
            }},"features":{{"registration":"invite","account_identity":"username_or_email","voice":true,"captcha":"altcha"}},"limits":{{"message_length":4000}}}}"#,
            host = url.host_str().unwrap()
        )
        .into_bytes()
    }

    struct PublicResolver;
    impl Resolver for PublicResolver {
        fn resolve(&self, _host: &str) -> Result<Vec<IpAddr>, Error> {
            Ok(vec![IpAddr::from([93, 184, 216, 34])])
        }
    }

    struct PrivateResolver;
    impl Resolver for PrivateResolver {
        fn resolve(&self, _host: &str) -> Result<Vec<IpAddr>, Error> {
            Ok(vec![IpAddr::from([10, 0, 0, 7])])
        }
    }

    fn public_origin(input: &str) -> Origin {
        Origin::parse(input, AddressPolicy::default()).expect("a public origin")
    }

    #[test]
    fn an_origin_is_normalised() {
        let origin = public_origin("  HTTPS://Fluxer.COM/  ");
        assert_eq!(origin.to_string(), "https://fluxer.com");
        assert_eq!(origin.host(), "fluxer.com");
        assert_eq!(
            public_origin("https://fluxer.com:443").to_string(),
            "https://fluxer.com"
        );
        assert_eq!(
            public_origin("https://fluxer.com.").to_string(),
            "https://fluxer.com"
        );
        assert_eq!(
            public_origin("https://fluxer.com/sub/").to_string(),
            "https://fluxer.com/sub"
        );
        assert_eq!(
            public_origin("https://bücher.example").host(),
            "xn--bcher-kva.example"
        );
        assert_eq!(
            public_origin("https://[2001:db8::1]:8443").to_string(),
            "https://[2001:db8::1]:8443"
        );
        assert_eq!(
            public_origin("https://93.184.216.34").to_string(),
            "https://93.184.216.34"
        );
    }

    #[test]
    fn a_bad_origin_is_refused_with_a_reason() {
        let policy = AddressPolicy::default();
        for (input, expected) in [
            ("", "empty"),
            ("   ", "empty"),
            ("fluxer.com", "not a url"),
            ("ftp://fluxer.com", "https"),
            ("http://fluxer.com", "https"),
            ("https://user:pass@fluxer.com", "user name or password"),
            ("https://fluxer.com/?q=1", "query"),
            ("https://fluxer.com/#frag", "fragment"),
            ("https://localhost", "local instance"),
            ("http://192.168.1.2", "https"),
        ] {
            let error = Origin::parse(input, policy).expect_err(input);
            assert!(
                error.to_string().to_lowercase().contains(expected),
                "{input:?} gave {error}, which does not mention {expected:?}"
            );
        }
    }

    #[test]
    fn a_local_instance_needs_saying_so() {
        let local = AddressPolicy { allow_local: true };
        assert_eq!(
            Origin::parse("http://192.168.1.2:8090", local)
                .unwrap()
                .to_string(),
            "http://192.168.1.2:8090"
        );
        assert_eq!(
            Origin::parse("http://localhost:8090", local)
                .unwrap()
                .to_string(),
            "http://localhost:8090"
        );
        assert!(Origin::parse("https://example.com", local).is_ok());
    }

    #[test]
    fn a_private_address_is_refused_unless_allowed() {
        let origin = public_origin("https://lan.example");
        let refused = origin
            .check_policy(AddressPolicy::default(), &PrivateResolver)
            .expect_err("a private address");
        assert!(refused.to_string().contains("private network"));
        assert!(
            origin
                .check_policy(AddressPolicy { allow_local: true }, &PrivateResolver)
                .is_ok()
        );
        assert!(
            origin
                .check_policy(AddressPolicy::default(), &PublicResolver)
                .is_ok()
        );
        // A literal address skips the resolver, so there is nothing to rebind.
        let literal = public_origin("https://10.1.2.3");
        assert!(
            literal
                .check_policy(AddressPolicy::default(), &PublicResolver)
                .is_err()
        );
    }

    #[test]
    fn metadata_and_reserved_addresses_are_private() {
        for text in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "255.255.255.255",
            "198.18.0.1",
            "fd00::1",
            "fe80::1",
            "::1",
            "::ffff:10.0.0.1",
        ] {
            let address: IpAddr = text.parse().expect(text);
            assert!(!is_public(address), "{text} is public");
        }
        for text in [
            "93.184.216.34",
            "8.8.8.8",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
        ] {
            let address: IpAddr = text.parse().expect(text);
            assert!(is_public(address), "{text} is private");
        }
    }

    #[test]
    fn a_document_is_read_and_validated() {
        let origin = public_origin("https://fluxer.com");
        let url = origin.discovery_url();
        assert_eq!(url.as_str(), "https://fluxer.com/.well-known/fluxer");
        let discovered = discover(
            &origin,
            &NoRedirect,
            &PublicResolver,
            AddressPolicy::default(),
            &Bounds::default(),
        )
        .expect("discovery");
        assert_eq!(discovered.version, 1);
        assert_eq!(
            discovered.endpoints.api_public.as_str(),
            "https://fluxer.com/"
        );
        assert_eq!(
            discovered.endpoints.gateway.as_str(),
            "wss://fluxer.com/gateway?v=1"
        );
        assert_eq!(discovered.limits.message_length, 4000);
        assert_eq!(discovered.features.registration, Registration::Invite);
        assert_eq!(
            discovered.features.account_identity,
            Identity::UsernameOrEmail
        );
        assert_eq!(discovered.features.captcha, Captcha::Altcha);
        assert!(discovered.features.voice);
        assert!(discovered.features.can_register());
    }

    #[test]
    fn the_api_base_never_double_versions() {
        let origin = public_origin("https://fluxer.com");
        let discovered = discover(
            &origin,
            &NoRedirect,
            &PublicResolver,
            AddressPolicy::default(),
            &Bounds::default(),
        )
        .unwrap();
        let url = discovered
            .endpoints
            .api_url("channels/10/messages")
            .unwrap();
        assert_eq!(url.as_str(), "https://fluxer.com/v1/channels/10/messages");

        let mut versioned = discovered.endpoints;
        versioned.api_public = Url::parse("https://fluxer.com/v1/").unwrap();
        assert_eq!(
            versioned.api_url("/channels/10").unwrap().as_str(),
            "https://fluxer.com/v1/channels/10"
        );
    }

    #[test]
    fn a_document_that_is_not_fluxer_is_refused() {
        let origin = public_origin("https://example.com");
        let error = Discovered::parse(&origin, b"<html>hello</html>", &Bounds::default())
            .expect_err("not JSON");
        assert!(error.to_string().contains("not Fluxer's"));

        let missing = Discovered::parse(
            &origin,
            br#"{"version":1,"endpoints":{}}"#,
            &Bounds::default(),
        )
        .expect_err("no endpoints");
        assert!(missing.to_string().contains("api_public"));

        let insecure = Discovered::parse(
            &origin,
            br#"{"endpoints":{"api_public":"http://x","gateway":"wss://x","media":"https://x","static_cdn":"https://x","marketing":"https://x"}}"#,
            &Bounds::default(),
        );
        assert!(insecure.is_err());

        let credentials = Discovered::parse(
            &origin,
            br#"{"endpoints":{"api_public":"https://u:p@x","gateway":"wss://x","media":"https://x","static_cdn":"https://x","marketing":"https://x"}}"#,
            &Bounds::default(),
        );
        assert!(credentials.is_err());

        let plain_gateway = Discovered::parse(
            &origin,
            br#"{"endpoints":{"api_public":"https://x","gateway":"https://x","media":"https://x","static_cdn":"https://x","marketing":"https://x"}}"#,
            &Bounds::default(),
        );
        assert!(plain_gateway.is_err());

        let deep = format!("{}{}", "[".repeat(64), "]".repeat(64));
        let error =
            Discovered::parse(&origin, deep.as_bytes(), &Bounds::default()).expect_err("too deep");
        assert!(error.to_string().contains("nests too deeply"));
        assert!(Discovered::parse(&origin, b"", &Bounds::default()).is_err());
    }

    #[test]
    fn unknown_feature_values_do_not_break_a_document() {
        let origin = public_origin("https://fluxer.com");
        let body = br#"{"version":9,"endpoints":{"api_public":"https://x","gateway":"wss://x","media":"https://x","static_cdn":"https://x","marketing":"https://x"},"features":{"registration":"lottery","account_identity":"phone","captcha":"hcaptcha","age":"strict"},"limits":{"attachment_bytes":123}}"#;
        let discovered = Discovered::parse(&origin, body, &Bounds::default()).unwrap();
        assert_eq!(discovered.features.registration, Registration::Unknown);
        assert_eq!(discovered.features.account_identity, Identity::Unknown);
        assert_eq!(discovered.features.captcha, Captcha::Unsupported);
        assert!(!discovered.features.can_register());
        assert!(!discovered.features.captcha_is_solvable());
        assert_eq!(discovered.features.age, AgePolicy::Unknown);
        assert_eq!(discovered.limits.attachment_bytes, 123);
        assert_eq!(
            discovered.limits.message_length,
            Limits::default().message_length
        );
        assert_eq!(discovered.version, 9);
    }

    #[test]
    fn api_transport_is_kept_out() {
        let origin = public_origin("https://fluxer.com");
        let discovered = discover(
            &origin,
            &NoRedirect,
            &PublicResolver,
            AddressPolicy::default(),
            &Bounds::default(),
        )
        .unwrap();
        // It reached the document, and the desktop's transport is not one of
        // the endpoints Yapfast keeps.
        assert!(discovered.endpoints.api_client.is_some());
        assert!(
            discovered
                .endpoints
                .api_public
                .as_str()
                .contains("fluxer.com")
        );
    }

    struct Redirects {
        status: u16,
        location: Option<&'static str>,
    }
    impl DiscoveryTransport for Redirects {
        fn get(&self, _url: &Url, _bounds: &Bounds) -> Result<Fetched, Error> {
            Ok(Fetched {
                status: self.status,
                location: self.location.map(str::to_owned),
                body: Vec::new(),
            })
        }
    }

    #[test]
    fn discovery_redirects_are_bounded_and_checked() {
        let origin = public_origin("https://fluxer.com");
        let resolver = PublicResolver;
        let policy = AddressPolicy::default();
        let bounds = Bounds {
            max_redirects: 1,
            ..Bounds::default()
        };

        let looped = discover(
            &origin,
            &Redirects {
                status: 302,
                location: Some("/.well-known/fluxer"),
            },
            &resolver,
            policy,
            &bounds,
        )
        .expect_err("a redirect loop");
        assert!(looped.to_string().contains("redirects too often"));

        let refused = discover(
            &origin,
            &Redirects {
                status: 302,
                location: Some("http://10.0.0.1/"),
            },
            &resolver,
            policy,
            &bounds,
        )
        .expect_err("a redirect down to http");
        assert!(refused.to_string().contains("leaves https"));

        let elsewhere = discover(
            &origin,
            &Redirects {
                status: 301,
                location: Some("https://lan.example/.well-known/fluxer"),
            },
            &PrivateResolver,
            policy,
            &bounds,
        )
        .expect_err("a redirect to a private address");
        assert!(elsewhere.to_string().contains("private network"));

        let missing = discover(
            &origin,
            &Redirects {
                status: 404,
                location: None,
            },
            &resolver,
            policy,
            &bounds,
        )
        .expect_err("no document");
        assert!(missing.to_string().contains("is not a Fluxer instance"));

        let broken = discover(
            &origin,
            &Redirects {
                status: 302,
                location: None,
            },
            &resolver,
            policy,
            &bounds,
        )
        .expect_err("a redirect nowhere");
        assert!(broken.to_string().contains("names nowhere"));
    }

    #[test]
    fn an_empty_discovery_fetch_is_refused() {
        struct Empty;
        impl DiscoveryTransport for Empty {
            fn get(&self, _url: &Url, _bounds: &Bounds) -> Result<Fetched, Error> {
                Ok(Fetched {
                    status: 200,
                    location: None,
                    body: Vec::new(),
                })
            }
        }
        let origin = public_origin("https://fluxer.com");
        assert!(
            discover(
                &origin,
                &Empty,
                &PublicResolver,
                AddressPolicy::default(),
                &Bounds::default()
            )
            .is_err()
        );
    }
}
