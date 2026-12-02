//! Signing in to an instance: what is asked for, what comes back, and what is
//! never allowed to be printed.
//!
//! Fluxer has four credential classes, and they are kept apart here so that a
//! user session can never be sent where a bot or admin credential belongs.
//! Yapfast's own sign-in uses [`Credential::User`] only; the others exist so a
//! route can name what it needs without any way to supply it by accident.

use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{Error, Secret};
use crate::instance::{Captcha, Discovered, Features, Identity};

pub mod webauthn;

/// What a route may be called with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Credential {
    /// A signed-in person's session, which is what Yapfast holds.
    User,
    /// A bot's token: a protocol capability, never a setting in the window.
    Bot,
    /// An OAuth2 application's scoped bearer token.
    OAuth2,
    /// An instance administrator's key, for `/v1/admin` only.
    Admin,
}

impl Credential {
    /// What the route needs, in words, when the account does not have it.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::User => "a signed-in account",
            Self::Bot => "a bot token, which Yapfast does not ask for",
            Self::OAuth2 => "an application's OAuth2 grant, which Yapfast does not ask for",
            Self::Admin => "an instance administrator's key, which Yapfast does not ask for",
        }
    }

    /// Refuses the call unless this is Yapfast's own user session: the answer
    /// that keeps bot, application and admin routes out of the window.
    pub fn require_user(self) -> Result<(), Error> {
        match self {
            Self::User => Ok(()),
            other => Err(Error::Capability(format!(
                "this is an instance or bot operation: it needs {}, and Yapfast signs in as a person",
                other.describe()
            ))),
        }
    }
}

/// What a person signs in with, which is the identity an instance advertises.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginIdentity {
    /// A user name.
    Username(String),
    /// An email address.
    Email(String),
}

impl LoginIdentity {
    /// Reads an identity, keeping it only if the instance accepts that kind.
    ///
    /// Which kind a typed string is, when both are allowed, is decided by the
    /// `@` an email address has and a user name may not.
    pub fn parse(text: &str, identity: Identity) -> Result<Self, Error> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::validation("the sign-in name is empty"));
        }
        if text.len() > 254 {
            return Err(Error::validation("the sign-in name is too long"));
        }
        if text.chars().any(char::is_control) {
            return Err(Error::validation(
                "the sign-in name has a control character in it",
            ));
        }
        let looks_like_email = text.contains('@');
        match (identity, looks_like_email) {
            (Identity::Email, false) => Err(Error::validation(
                "this instance signs in with an email address",
            )),
            (Identity::Username, true) => Err(Error::validation(
                "this instance signs in with a user name, not an email address",
            )),
            (_, true) => {
                // An address an instance cannot have issued is refused before
                // the password is ever sent anywhere.
                if text.starts_with('@') || text.ends_with('@') {
                    return Err(Error::validation("the email address is incomplete"));
                }
                Ok(Self::Email(text.to_owned()))
            }
            (_, false) => Ok(Self::Username(text.to_owned())),
        }
    }

    /// The text to send.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Username(name) | Self::Email(name) => name,
        }
    }
}

/// The body of a sign-in request.
pub struct LoginRequest {
    /// The user name or email address.
    pub login: String,
    /// The password, which prints itself nowhere.
    pub password: Secret,
    /// A solution to the instance's CAPTCHA, when it asked for one.
    pub captcha_token: Option<Secret>,
    /// An MFA code, once one was asked for in a second step.
    pub mfa_code: Option<Secret>,
}

impl LoginRequest {
    /// A first-step sign-in: identity and password, nothing more.
    #[must_use]
    pub fn new(identity: &LoginIdentity, password: Secret) -> Self {
        Self {
            login: identity.as_str().to_owned(),
            password,
            captcha_token: None,
            mfa_code: None,
        }
    }

    /// The same request, with the instance's CAPTCHA solution.
    #[must_use]
    pub fn with_captcha(mut self, token: Secret) -> Self {
        self.captcha_token = Some(token);
        self
    }

    /// The same request, with an MFA code.
    #[must_use]
    pub fn with_mfa(mut self, code: Secret) -> Self {
        self.mfa_code = Some(code);
        self
    }

    /// The JSON Fluxer is sent, with no secret printed if this is ever logged.
    #[must_use]
    pub fn json(&self) -> serde_json::Value {
        let mut body = serde_json::json!({
            "login": self.login,
            "password": self.password.expose(),
        });
        let object = body.as_object_mut().expect("an object");
        if let Some(token) = &self.captcha_token {
            object.insert("captcha_token".into(), token.expose().into());
        }
        if let Some(code) = &self.mfa_code {
            object.insert("mfa_code".into(), code.expose().into());
        }
        body
    }
}

impl fmt::Debug for LoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginRequest")
            .field("login", &self.login)
            .field("password", &self.password)
            .field("captcha_token", &self.captcha_token)
            .field("mfa_code", &self.mfa_code)
            .finish()
    }
}

/// What an instance answered a sign-in with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginOutcome {
    /// Signed in, with a session token.
    SignedIn(Session),
    /// A code from an authenticator app is needed next.
    Mfa(MfaChallenge),
    /// The password is right and a fresh single sign-on is needed.
    Sso {
        /// Where to send the browser to.
        url: String,
        /// The state the return carries back, which is what proves it is ours.
        state: String,
    },
    /// The instance wants an ALTCHA solution before it will go on.
    Captcha(Box<serde_json::Value>),
    /// The instance says the account must be verified first.
    Unverified,
    /// The instance refused the sign-in and said why, which the caller shows
    /// as it stands: it is not a step the flow can move on from.
    Refused(String),
}

/// What MFA is being asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MfaChallenge {
    /// A six-digit code from an authenticator app.
    Totp {
        /// How long the current code stays valid, in milliseconds.
        expiry_ms: u64,
    },
    /// A WebAuthn assertion from a security key.
    ///
    /// Yapfast does not hold the key: the window asks the platform's own
    /// authenticator for an answer, and what comes back is checked here before
    /// it is sent on.
    WebAuthn(webauthn::Request),
    /// A recovery code, used in place of the usual second factor.
    Recovery,
}

impl MfaChallenge {
    /// Whether Yapfast can answer this by itself.
    #[must_use]
    pub fn is_answerable(&self) -> bool {
        // A code, a recovery code and the platform's own authenticator are all
        // answers this build can ask for; nothing here is refused.
        matches!(self, Self::Totp { .. } | Self::Recovery | Self::WebAuthn(_))
    }
}

/// A signed-in session, as memory holds it.
///
/// The token is a [`Secret`]: `Debug` on anything holding a session, including
/// a snapshot written to disk, prints `<redacted>` where the token was.
#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    /// The token to send on every user route.
    pub token: Secret,
    /// Whether the instance asked for a CAPTCHA first.
    pub captcha_solved: bool,
}

impl Session {
    /// A session from a token the instance issued.
    #[must_use]
    pub fn new(token: impl Into<String>) -> Self {
        Self {
            token: Secret::new(token),
            captcha_solved: false,
        }
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("token", &self.token)
            .field("captcha_solved", &self.captcha_solved)
            .finish()
    }
}

/// How a session is stored: the key it lives under, never the token itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRecord {
    /// Yapfast's name for the account.
    pub account: crate::id::FluxerAccountId,
    /// The instance.
    pub instance: crate::id::FluxerInstanceKey,
    /// The user on that instance.
    pub user: crate::id::FluxerUserId,
    /// Whether the session has been through sudo mode.
    pub sudo_until_ms: Option<u64>,
}

impl SessionRecord {
    /// The OS credential store's key for this account's token.
    ///
    /// It names the account, the instance and the user, so two accounts on one
    /// instance, or one user on two, never share a key.
    #[must_use]
    pub fn keyring_entry(&self) -> String {
        format!(
            "yapfast-fluxer:{}:{}:{}",
            self.account, self.instance, self.user
        )
    }
}

/// Sudo mode, which some destructive operations ask for on top of a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sudo {
    /// The proof the instance issued, sent as `X-Fluxer-Sudo-Mode-JWT`.
    pub jwt: Secret,
    /// When it expires, in milliseconds since the Unix epoch.
    pub expires_at_ms: u64,
}

impl Sudo {
    /// Whether the proof is still good at `now_ms`.
    #[must_use]
    pub const fn is_valid(&self, now_ms: u64) -> bool {
        now_ms < self.expires_at_ms
    }

    /// The header a request needs while sudo mode lasts.
    #[must_use]
    pub fn header(&self) -> (String, String) {
        (
            "X-Fluxer-Sudo-Mode-JWT".to_owned(),
            self.jwt.expose().to_owned(),
        )
    }
}

/// Where a sign-in has got to, as an explicit machine.
///
/// The window drives this; the crate only decides what may happen next. A
/// password is dropped the moment it is spent, so a later sudo request cannot
/// be made convenient by keeping one.
#[derive(Clone, Debug, PartialEq)]
pub enum Flow {
    /// Nothing asked yet: the instance's discovery decides what to show.
    Start {
        /// The instance, and what it asks for.
        discovered: Box<Discovered>,
    },
    /// The credentials are being sent.
    SigningIn {
        /// What was typed, which stays for a retry after a CAPTCHA.
        identity: LoginIdentity,
        /// What the instance asks for.
        features: Box<Features>,
    },
    /// An MFA code is needed.
    Mfa {
        /// The identity being signed in.
        identity: LoginIdentity,
        /// What was asked for.
        challenge: MfaChallenge,
    },
    /// A CAPTCHA has to be solved before the request can be repeated.
    Captcha {
        /// The challenge to solve, from the instance's `CAPTCHA_REQUIRED`.
        challenge: Box<serde_json::Value>,
    },
    /// The browser finishes a single sign-on and the state comes back.
    Sso {
        /// The identity being signed in.
        identity: LoginIdentity,
        /// The state the return has to match.
        state: String,
    },
    /// Signed in.
    SignedIn {
        /// The session.
        session: Session,
    },
    /// Stopped, with the reason to show.
    Failed(String),
    /// Cancelled by the person, which leaves no account behind.
    Cancelled,
}

impl Flow {
    /// Starts a flow at an instance.
    #[must_use]
    pub fn start(discovered: Discovered) -> Self {
        Self::Start {
            discovered: Box::new(discovered),
        }
    }

    /// Whether a sign-in can begin with a password at all.
    pub fn begin(&self, identity: LoginIdentity) -> Result<Self, Error> {
        let Self::Start { discovered } = self else {
            return Err(Error::validation("this sign-in has already started"));
        };
        // Signing in is always allowed; `features.registration` only says
        // whether a new account can be made there.
        if matches!(discovered.features.captcha, Captcha::Unsupported) {
            return Err(Error::Capability(
                "this instance asks for a CAPTCHA Yapfast cannot answer".to_owned(),
            ));
        }
        let identity =
            LoginIdentity::parse(identity.as_str(), discovered.features.account_identity)?;
        Ok(Self::SigningIn {
            identity,
            features: Box::new(discovered.features.clone()),
        })
    }

    /// What the instance answered, moved into the next state.
    pub fn answered(&self, outcome: LoginOutcome) -> Result<Self, Error> {
        match (self, outcome) {
            (Self::SigningIn { .. }, LoginOutcome::SignedIn(session)) => {
                Ok(Self::SignedIn { session })
            }
            (
                Self::SigningIn { identity, .. } | Self::Mfa { identity, .. },
                LoginOutcome::Mfa(challenge),
            ) => {
                // Every kind of second factor is one this build can ask for:
                // a code, a recovery code, or the platform's own authenticator.
                Ok(Self::Mfa {
                    identity: identity.clone(),
                    challenge,
                })
            }
            (
                Self::SigningIn { identity, .. } | Self::Mfa { identity, .. },
                LoginOutcome::Sso { url: _, state },
            ) => Ok(Self::Sso {
                identity: identity.clone(),
                state,
            }),
            (Self::SigningIn { .. } | Self::Mfa { .. }, LoginOutcome::Captcha(challenge)) => {
                Err(Error::CaptchaRequired(challenge))
            }
            (Self::SigningIn { .. }, LoginOutcome::Unverified) => Ok(Self::Failed(
                "this account has to be verified before it can sign in".to_owned(),
            )),
            (Self::Mfa { .. }, LoginOutcome::SignedIn(session)) => Ok(Self::SignedIn { session }),
            // The instance refused, which ends the flow with what it said.
            (_, LoginOutcome::Refused(reason)) => Ok(Self::Failed(reason)),
            (_, outcome) => Err(Error::validation(format!(
                "the sign-in is not waiting for {outcome:?}"
            ))),
        }
    }

    /// Stops the flow, keeping what went wrong to show.
    #[must_use]
    pub fn failed(&self, reason: impl Into<String>) -> Self {
        Self::Failed(reason.into())
    }

    /// Whether the flow has finished, one way or the other.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        matches!(
            self,
            Self::SignedIn { .. } | Self::Failed(_) | Self::Cancelled
        )
    }
}

/// The parameters of an ALTCHA v2 challenge, which is what Fluxer sends.
///
/// The challenge itself is kept as the JSON the instance sent, because its
/// signature covers those parameters and the token carries them back
/// unchanged: a field this build does not model still round-trips.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AltchaParams {
    /// The algorithm: `PBKDF2/SHA-256` is the only one Yapfast solves.
    pub algorithm: String,
    /// The nonce, hex, which the counter is appended to.
    pub nonce: String,
    /// The salt, hex, the key is derived against.
    pub salt: String,
    /// How many derivations the key takes.
    pub cost: u32,
    /// How long the key is, in bytes.
    #[serde(default = "full_key", rename = "keyLength")]
    pub key_length: usize,
    /// The start of the key the counter has to produce, hex.
    #[serde(default, rename = "keyPrefix")]
    pub key_prefix: String,
}

/// The key length an instance asks for when it does not say.
fn full_key() -> usize {
    32
}

/// The parameters inside a challenge, which every version carries under this
/// one name.
pub fn challenge_parameters(challenge: &serde_json::Value) -> Result<AltchaParams, Error> {
    let parameters = challenge
        .get("parameters")
        .ok_or_else(|| Error::api("the CAPTCHA challenge has no parameters"))?;
    serde_json::from_value(parameters.clone())
        .map_err(|err| Error::api(format!("the CAPTCHA challenge is not ALTCHA v2's: {err}")))
}

/// A solved challenge: what goes in `X-Captcha-Token`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AltchaSolution {
    /// The number that matched.
    pub number: u64,
    /// The token to send: the solution, base64.
    pub token: Secret,
}

/// Solves an ALTCHA v2 challenge within `budget`.
///
/// A solution is the counter whose `PBKDF2/SHA-256` key, derived from the
/// nonce with that counter appended and salted with the salt the instance sent,
/// starts with the key prefix it asked for. The counter space is the instance's
/// own, so the search ends when the clock does rather than at a number nobody
/// will reach; a challenge that is not solved in time ends as
/// [`Error::CaptchaRequired`], which the sign-in shows rather than retrying.
pub fn solve_altcha(
    challenge: &serde_json::Value,
    budget: std::time::Duration,
) -> Result<AltchaSolution, Error> {
    let params = challenge_parameters(challenge)?;
    if params.algorithm != "PBKDF2/SHA-256" {
        return Err(Error::Capability(format!(
            "this instance's CAPTCHA uses {}, which Yapfast cannot solve",
            params.algorithm
        )));
    }
    // One block of HMAC-SHA-256 is what this derivation produces; a longer key
    // would need a second, which no instance in the wild asks for.
    if params.key_length == 0 || params.key_length > 32 {
        return Err(Error::Capability(format!(
            "this instance's CAPTCHA asks for a {} byte key, which Yapfast does not derive",
            params.key_length
        )));
    }
    let prefix = params.key_prefix.to_ascii_lowercase();
    if prefix.is_empty() || prefix.len() > params.key_length * 2 {
        return Err(Error::api("the CAPTCHA's key prefix is not a prefix"));
    }
    let nonce = unhex(&params.nonce).ok_or_else(|| Error::api("the CAPTCHA nonce is not hex"))?;
    let salt = unhex(&params.salt).ok_or_else(|| Error::api("the CAPTCHA salt is not hex"))?;
    let started = std::time::Instant::now();
    let mut password = Vec::with_capacity(nonce.len() + 4);
    for counter in 0u64.. {
        if started.elapsed() > budget {
            return Err(Error::CaptchaRequired(Box::new(challenge.clone())));
        }
        let Some(counted) = u32::try_from(counter).ok() else {
            return Err(Error::CaptchaRequired(Box::new(challenge.clone())));
        };
        password.clear();
        password.extend_from_slice(&nonce);
        password.extend_from_slice(&counted.to_be_bytes());
        let digest = pbkdf2_sha256(&password, &salt, params.cost).0;
        let key = hex(&digest[..params.key_length]);
        if key.starts_with(&prefix) {
            // The challenge goes back inside the token as it arrived: the
            // instance checks its own signature over those bytes.
            let solution = serde_json::json!({
                "challenge": challenge,
                "solution": {
                    "counter": counter,
                    "derivedKey": key,
                },
            });
            let token = base64_encode(solution.to_string().as_bytes());
            return Ok(AltchaSolution {
                number: counter,
                token: Secret::new(token),
            });
        }
    }
    Err(Error::CaptchaRequired(Box::new(challenge.clone())))
}

/// The bytes a hex string spells, or nothing when it does not spell any.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    let digit = |byte: u8| match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    };
    text.as_bytes()
        .chunks(2)
        .map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?))
        .collect()
}

/// The bytes a base64 string spells, which the tests read a token back with.
#[cfg(test)]
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in text.bytes() {
        if byte == b'=' {
            break;
        }
        let value = match byte {
            b'+' => 62,
            b'/' => 63,
            _ => {
                let position = TABLE.iter().position(|&candidate| candidate == byte)?;
                u8::try_from(position).ok()?
            }
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((buffer >> bits) & 0xff).ok()?);
        }
    }
    Some(out)
}

fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let value = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i < chunk.len() + 1 {
                let index = ((value >> (18 - 6 * i)) & 0x3f) as usize;
                out.push(char::from(TABLE[index]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        text.push(char::from(DIGITS[usize::from(byte >> 4)]));
        text.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    text
}

/// PBKDF2 with HMAC-SHA-256, which is all an ALTCHA v2 challenge needs.
struct Digest32([u8; 32]);

/// PBKDF2 with HMAC-SHA-256, one block of it: the whole key an ALTCHA challenge
/// is derived from.
///
/// The block index is part of the first round's message, `INT(1)` big-endian
/// after the salt, as RFC 8018 has it. Without it the derivation is some other
/// function's, and no counter this instance names would ever match.
fn pbkdf2_sha256(password: &[u8], salt: &[u8], rounds: u32) -> Digest32 {
    let mut block = Vec::with_capacity(salt.len() + 4);
    block.extend_from_slice(salt);
    block.extend_from_slice(&1u32.to_be_bytes());
    let mut previous = hmac(password, &block);
    let mut key = previous;
    for _ in 1..rounds.max(1) {
        previous = hmac(password, &previous);
        for (byte, next) in key.iter_mut().zip(previous.iter()) {
            *byte ^= next;
        }
    }
    Digest32(key)
}

fn hmac(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        let digest = Sha256::digest(key);
        block[..32].copy_from_slice(&digest);
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    let mut outer = Sha256::new();
    for byte in block {
        inner.update([byte ^ 0x36]);
        outer.update([byte ^ 0x5c]);
    }
    inner.update(message);
    let inner = inner.finalize();
    outer.update(inner);
    let mut out = [0u8; 32];
    out.copy_from_slice(&outer.finalize());
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::instance::{AddressPolicy, Limits, Origin, RawEndpoints};

    fn discovered(identity: Identity, captcha: Captcha) -> Discovered {
        let origin = Origin::parse("https://fluxer.com", AddressPolicy::default()).unwrap();
        let endpoints = RawEndpoints {
            api_public: Some("https://fluxer.com".to_owned()),
            gateway: Some("wss://fluxer.com/gateway".to_owned()),
            media: Some("https://fluxer.com/media".to_owned()),
            static_cdn: Some("https://fluxer.com/static".to_owned()),
            marketing: Some("https://fluxer.com".to_owned()),
            ..RawEndpoints::default()
        };
        Discovered {
            origin: origin.clone(),
            version: 1,
            endpoints: endpoints.validate(&origin).unwrap(),
            features: Features {
                account_identity: identity,
                captcha,
                registration: crate::instance::Registration::Invite,
                ..Features::default()
            },
            limits: Limits::default(),
        }
    }

    #[test]
    fn a_session_never_prints_its_token() {
        let session = Session::new("very-secret");
        assert!(!format!("{session:?}").contains("very-secret"));
        assert!(format!("{session:?}").contains("<redacted>"));
        assert_eq!(session.token.expose(), "very-secret");
    }

    #[test]
    fn a_login_request_never_prints_its_password() {
        let identity = LoginIdentity::Username("ann".to_owned());
        let request = LoginRequest::new(&identity, Secret::new("hunter2"))
            .with_mfa(Secret::new("123456"))
            .with_captcha(Secret::new("solution"));
        let debug = format!("{request:?}");
        assert!(!debug.contains("hunter2"), "{debug}");
        assert!(!debug.contains("123456"), "{debug}");
        assert!(!debug.contains("solution"), "{debug}");

        // The body does carry them: it is what Fluxer is sent.
        let json = request.json();
        assert_eq!(json["login"], "ann");
        assert_eq!(json["password"], "hunter2");
        assert_eq!(json["mfa_code"], "123456");
        assert_eq!(json["captcha_token"], "solution");
        assert_eq!(json.to_string().matches("login").count(), 1);
    }

    #[test]
    fn a_bare_login_request_carries_no_second_step() {
        let identity = LoginIdentity::Username("ann".to_owned());
        let json = LoginRequest::new(&identity, Secret::new("p")).json();
        assert!(json.get("mfa_code").is_none());
        assert!(json.get("captcha_token").is_none());
    }

    #[test]
    fn the_identity_follows_the_instance() {
        let email = LoginIdentity::parse("ann@example.com", Identity::UsernameOrEmail).unwrap();
        assert_eq!(email, LoginIdentity::Email("ann@example.com".to_owned()));
        let name = LoginIdentity::parse("  ann ", Identity::UsernameOrEmail).unwrap();
        assert_eq!(name, LoginIdentity::Username("ann".to_owned()));

        assert!(LoginIdentity::parse("ann", Identity::Email).is_err());
        assert!(LoginIdentity::parse("ann@example.com", Identity::Username).is_err());
        assert!(LoginIdentity::parse("ann@example.com", Identity::Email).is_ok());
        assert!(LoginIdentity::parse("", Identity::UsernameOrEmail).is_err());
        assert!(LoginIdentity::parse("   ", Identity::Username).is_err());
        assert!(LoginIdentity::parse("@example.com", Identity::Email).is_err());
        assert!(LoginIdentity::parse("ann@", Identity::Email).is_err());
        assert!(LoginIdentity::parse("an\nn", Identity::Username).is_err());
        assert!(LoginIdentity::parse(&"a".repeat(255), Identity::Username).is_err());
        // What this build does not know is a user name, which the instance
        // refuses if it wanted something else.
        assert!(LoginIdentity::parse("ann", Identity::Unknown).is_ok());
    }

    #[test]
    fn only_a_user_session_may_call_a_route() {
        assert!(Credential::User.require_user().is_ok());
        for credential in [Credential::Bot, Credential::OAuth2, Credential::Admin] {
            let error = credential.require_user().expect_err("not a person's");
            assert!(error.to_string().contains("Yapfast signs in as a person"));
        }
    }

    #[test]
    fn signing_in_goes_through_its_steps() {
        let flow = Flow::start(discovered(Identity::UsernameOrEmail, Captcha::None));
        let flow = flow
            .begin(LoginIdentity::Username("ann".to_owned()))
            .expect("a start");
        assert!(matches!(flow, Flow::SigningIn { .. }));

        let flow = flow
            .answered(LoginOutcome::Mfa(MfaChallenge::Totp { expiry_ms: 30_000 }))
            .expect("a code is asked for");
        assert!(matches!(flow, Flow::Mfa { .. }));
        assert!(!flow.is_finished());

        let flow = flow
            .answered(LoginOutcome::SignedIn(Session::new("token")))
            .expect("signed in");
        assert!(flow.is_finished());
        match flow {
            Flow::SignedIn { session } => assert_eq!(session.token.expose(), "token"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_flow_that_is_not_waiting_is_refused() {
        let flow = Flow::start(discovered(Identity::Username, Captcha::None));
        // Nothing has been typed, so there is nothing to answer.
        assert!(
            flow.answered(LoginOutcome::SignedIn(Session::new("t")))
                .is_err()
        );

        let flow = flow
            .begin(LoginIdentity::Username("ann".to_owned()))
            .unwrap();
        // A start cannot be started again.
        assert!(
            flow.begin(LoginIdentity::Username("ann".to_owned()))
                .is_err()
        );

        let cancelled = Flow::Cancelled;
        assert!(cancelled.is_finished());
        assert!(
            cancelled
                .begin(LoginIdentity::Username("ann".to_owned()))
                .is_err()
        );
    }

    #[test]
    fn a_captcha_and_an_unverifiable_instance_stop_the_flow() {
        let unsupported = Flow::start(discovered(Identity::Username, Captcha::Unsupported));
        let error = unsupported
            .begin(LoginIdentity::Username("ann".to_owned()))
            .expect_err("a CAPTCHA Yapfast cannot answer");
        assert!(error.to_string().contains("cannot answer"));

        let challenge = serde_json::json!({"parameters": {"algorithm": "PBKDF2/SHA-256"}});
        let captcha = Flow::start(discovered(Identity::Username, Captcha::Altcha))
            .begin(LoginIdentity::Username("ann".to_owned()))
            .unwrap()
            .answered(LoginOutcome::Captcha(Box::new(challenge.clone())))
            .expect_err("a challenge");
        assert_eq!(captcha, Error::CaptchaRequired(Box::new(challenge)));
    }

    #[test]
    fn a_security_key_is_asked_of_the_platform_and_answered_by_it() {
        let flow = Flow::start(discovered(Identity::Username, Captcha::None))
            .begin(LoginIdentity::Username("ann".to_owned()))
            .unwrap();
        // The challenge reaches the platform's own API as it came, and the
        // flow waits for the answer rather than refusing the account.
        let request = webauthn::Request {
            challenge: "AAECAwQFBgc".to_owned(),
            rp_id: "fluxer.com".to_owned(),
            allow_credentials: Vec::new(),
            timeout_ms: 60_000,
            user_verification: webauthn::UserVerification::Preferred,
        };
        let next = flow
            .answered(LoginOutcome::Mfa(MfaChallenge::WebAuthn(request.clone())))
            .expect("a key can be asked");
        match next {
            Flow::Mfa {
                challenge: MfaChallenge::WebAuthn(asked),
                ..
            } => assert_eq!(asked, request),
            other => panic!("{other:?}"),
        }
        assert!(MfaChallenge::WebAuthn(request).is_answerable());
        assert!(MfaChallenge::Recovery.is_answerable());
    }

    #[test]
    fn unverified_and_single_sign_on_are_states_of_their_own() {
        let flow = Flow::start(discovered(Identity::Username, Captcha::None))
            .begin(LoginIdentity::Username("ann".to_owned()))
            .unwrap();
        let sso = flow
            .answered(LoginOutcome::Sso {
                url: "https://fluxer.com/sso?state=xyz".to_owned(),
                state: "xyz".to_owned(),
            })
            .unwrap();
        match &sso {
            Flow::Sso { state, identity } => {
                assert_eq!(state, "xyz");
                assert_eq!(identity.as_str(), "ann");
            }
            other => panic!("{other:?}"),
        }
        assert!(!sso.is_finished());

        let unverified = flow
            .answered(LoginOutcome::Unverified)
            .expect("a state to show");
        assert!(unverified.is_finished());
        assert!(matches!(unverified, Flow::Failed(_)));
    }

    #[test]
    fn sudo_mode_expires_and_carries_its_own_header() {
        let sudo = Sudo {
            jwt: Secret::new("proof"),
            expires_at_ms: 1_000,
        };
        assert!(sudo.is_valid(999));
        assert!(!sudo.is_valid(1_000));
        assert!(!sudo.is_valid(1_001));
        let (name, value) = sudo.header();
        assert_eq!(name, "X-Fluxer-Sudo-Mode-JWT");
        assert_eq!(value, "proof");
        assert!(!format!("{sudo:?}").contains("proof"));
    }

    #[test]
    fn a_session_record_names_the_account_it_belongs_to() {
        let record = SessionRecord {
            account: crate::id::FluxerAccountId::new(),
            instance: crate::id::FluxerInstanceKey::official(),
            user: crate::id::FluxerUserId::parse("10").unwrap(),
            sudo_until_ms: None,
        };
        let key = record.keyring_entry();
        let other = SessionRecord {
            account: crate::id::FluxerAccountId::new(),
            ..record
        };
        assert_ne!(key, other.keyring_entry());
        assert!(key.starts_with("yapfast-fluxer:"));
        assert!(!key.contains("token"));
    }

    /// The bytes a hex string spells, for the tests in `service::signin` too.
    pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
        super::unhex(text)
    }

    /// The hex a derived key spells.
    pub(crate) fn pbkdf2(password: &[u8], salt: &str, rounds: u32) -> String {
        hex(&super::pbkdf2_sha256(password, &super::unhex(salt).expect("hex"), rounds).0)
    }

    /// A v2 challenge whose key prefix the counter `number` produces, built the
    /// way an instance builds one.
    fn challenge_for(number: u64, algorithm: &str) -> serde_json::Value {
        let nonce = "00112233445566778899aabbccddeeff";
        let salt = "fedcba98765432100123456789abcdef";
        let mut password = unhex(nonce).expect("hex");
        password.extend_from_slice(&u32::try_from(number).expect("a counter").to_be_bytes());
        let digest = pbkdf2_sha256(&password, &unhex(salt).expect("hex"), 1).0;
        serde_json::json!({
            "parameters": {
                "algorithm": algorithm,
                "nonce": nonce,
                "salt": salt,
                "cost": 1,
                "keyLength": 32,
                "keyPrefix": hex(&digest[..4]),
            },
            "signature": "sig",
        })
    }

    #[test]
    fn the_key_derivation_is_the_one_the_instance_names() {
        // RFC 8018's own vectors for PBKDF2-HMAC-SHA-256, and one derived from
        // chat.desu.re's challenge: the counter that spells its key prefix.
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 1).0),
            "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
        );
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 2).0),
            "ae4d0c95af6b46d32d0adff928f06dd02a303f8ef3c251dfd6e2d85a95474c43"
        );
        assert_eq!(
            hex(&pbkdf2_sha256(b"password", b"salt", 4096).0),
            "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
        );
        // A round of zero is one, as the RFC requires, not none.
        assert_eq!(
            pbkdf2_sha256(b"password", b"salt", 0).0,
            pbkdf2_sha256(b"password", b"salt", 1).0
        );

        let mut password = unhex("df4545b1d8f099a3583b511da494c7d1").expect("hex");
        password.extend_from_slice(&972u32.to_be_bytes());
        let derived = pbkdf2_sha256(
            &password,
            &unhex("e5be49cfb392023a2eb3ffd4a00e124f").expect("hex"),
            5000,
        );
        assert!(hex(&derived.0).starts_with("9087caf85af375e51122bcd8c79e20c7"));
    }

    #[test]
    fn an_altcha_v2_challenge_is_solved() {
        let challenge = challenge_for(37, "PBKDF2/SHA-256");
        let solution =
            solve_altcha(&challenge, std::time::Duration::from_secs(30)).expect("a solution");
        assert_eq!(solution.number, 37);
        let printed = format!("{:?}", solution.token);
        assert!(!printed.contains(solution.token.expose()));

        // The token carries the challenge back as it arrived, and the answer.
        let raw = base64_decode(solution.token.expose()).expect("base64");
        let json: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        assert_eq!(json["challenge"], challenge);
        assert_eq!(json["solution"]["counter"], 37);
        assert_eq!(json["solution"]["derivedKey"].as_str().unwrap().len(), 64);

        // A counter of zero is a solution too, and the first one tried.
        assert_eq!(
            solve_altcha(
                &challenge_for(0, "PBKDF2/SHA-256"),
                std::time::Duration::from_secs(30)
            )
            .unwrap()
            .number,
            0
        );
    }

    #[test]
    fn an_unsolvable_challenge_is_refused() {
        let other_algorithm = solve_altcha(
            &challenge_for(7, "SHA-512"),
            std::time::Duration::from_secs(30),
        )
        .expect_err("an algorithm Yapfast cannot solve");
        assert!(other_algorithm.to_string().contains("SHA-512"));

        // A prefix nothing reaches runs out of time rather than spinning.
        let mut unreachable = challenge_for(999, "PBKDF2/SHA-256");
        unreachable["parameters"]["keyPrefix"] = serde_json::json!("f".repeat(64));
        assert!(matches!(
            solve_altcha(&unreachable, std::time::Duration::from_millis(50)).unwrap_err(),
            Error::CaptchaRequired(_)
        ));

        // A challenge with no parameters, or ones that are not hex, is refused
        // rather than guessed at.
        assert!(solve_altcha(&serde_json::json!({}), std::time::Duration::from_secs(1)).is_err());
        let mut garbage = challenge_for(7, "PBKDF2/SHA-256");
        garbage["parameters"]["nonce"] = serde_json::json!("!!!");
        assert!(solve_altcha(&garbage, std::time::Duration::from_secs(1)).is_err());
        let mut short = challenge_for(7, "PBKDF2/SHA-256");
        short["parameters"]["keyLength"] = serde_json::json!(64);
        assert!(solve_altcha(&short, std::time::Duration::from_secs(1)).is_err());
    }

    #[test]
    fn base64_round_trips_every_length() {
        for length in 0..9usize {
            let bytes: Vec<u8> = (0..length).map(|i| (i as u8) * 37 + 1).collect();
            let encoded = base64_encode(&bytes);
            assert_eq!(encoded.len() % 4, 0, "{encoded}");
            assert_eq!(base64_decode(&encoded).as_deref(), Some(bytes.as_slice()));
        }
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b""), "");
    }
}
