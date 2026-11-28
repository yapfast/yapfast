//! Voice and streams, as Fluxer signals them, and the LiveKit session they open.
//!
//! Fluxer's voice is LiveKit, but its grant is not Discord's and its consent
//! rules are its own: a private call may fall back to peer-to-peer, which needs
//! the people in it to agree to it first.
//!
//! [`Signalling`] is the protocol: the grants, the regions, the typed failures.
//! [`Media`] is the session those grants open, over Yapfast's one LiveKit
//! stack, so Fluxer voice and Matrix voice share the audio, the camera and the
//! screen pipeline rather than each carrying its own.
//!
//! `e2ee_key` is described exactly as Fluxer documents it: a key the server
//! hands out for the room's transport. It is not end-to-end encryption, and
//! nothing here lets the window claim that it is.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::model::Id;

/// What a voice connection is given when it joins.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Grant {
    /// The LiveKit endpoint to connect to.
    pub endpoint: String,
    /// The token for that endpoint.
    pub token: String,
    /// The region the instance put the call in.
    #[serde(default)]
    pub region: Option<String>,
}

/// What a peer-to-peer call needs before it can start.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct P2pGrant {
    /// The ICE servers to gather with.
    #[serde(default)]
    pub ice_servers: Vec<IceServer>,
    /// Whether the call is peer-to-peer at all.
    #[serde(default)]
    pub enabled: bool,
}

/// One ICE server.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct IceServer {
    /// Its address.
    pub urls: Vec<String>,
    /// Its user, when it needs one.
    #[serde(default)]
    pub username: Option<String>,
    /// Its password, kept out of every log.
    #[serde(default)]
    pub credential: Option<String>,
}

impl IceServer {
    /// The server without its credentials, for a diagnostic.
    #[must_use]
    pub fn redacted(&self) -> Self {
        Self {
            urls: self.urls.clone(),
            username: self.username.as_ref().map(|_| "<redacted>".to_owned()),
            credential: self.credential.as_ref().map(|_| "<redacted>".to_owned()),
        }
    }
}

/// What a channel's call is doing.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Call {
    /// The channel the call is in.
    pub channel_id: Id,
    /// The people in it.
    #[serde(default)]
    pub participants: Vec<Id>,
    /// The region it is in.
    #[serde(default)]
    pub region: Option<String>,
    /// Whether it rings rather than gathering at once.
    #[serde(default)]
    pub ringing: Vec<Id>,
    /// The call's state, as the instance names it.
    #[serde(default)]
    pub state: Option<String>,
}

/// What a person's voice state is doing.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct VoiceState {
    /// The guild, when the call is in one.
    #[serde(default)]
    pub guild_id: Option<Id>,
    /// The channel.
    #[serde(default)]
    pub channel_id: Option<Id>,
    /// The person.
    #[serde(default)]
    pub user_id: Option<Id>,
    /// Whether their microphone is muted.
    #[serde(default)]
    pub self_mute: bool,
    /// Whether their sound is off.
    #[serde(default)]
    pub self_deaf: bool,
    /// Whether they are sending a picture.
    #[serde(default)]
    pub self_video: bool,
    /// Whether they are sharing a screen.
    #[serde(default)]
    pub self_stream: bool,
    /// A server-side mute.
    #[serde(default)]
    pub mute: bool,
    /// A server-side deafen.
    #[serde(default)]
    pub deaf: bool,
}

impl VoiceState {
    /// Whether the person is in a call at all.
    #[must_use]
    pub fn is_in_call(&self) -> bool {
        self.channel_id.is_some()
    }

    /// Whether anyone may hear them.
    #[must_use]
    pub const fn is_audible(&self) -> bool {
        !self.self_mute && !self.mute && !self.self_deaf && !self.deaf
    }
}

/// A grant the instance answered with, and what it took to get it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answered {
    /// The LiveKit grant.
    pub grant: Grant,
    /// Whether the call is end-to-end encrypted.
    ///
    /// This is `false` for every Fluxer call Yapfast can join: the instance
    /// hands out a transport key, which the server holds too. The field exists
    /// so the window can never infer otherwise.
    pub e2e: bool,
    /// Whether the call fell back to peer-to-peer.
    pub peer_to_peer: bool,
    /// A key the instance sent for the room's transport.
    pub transport_key: Option<String>,
}

impl Answered {
    /// What the session needs to connect, as the one LiveKit stack takes it.
    ///
    /// The shape is `matrix_rtc_livekit::SfuToken`: an endpoint and a token,
    /// which is what a Fluxer grant is. Converting here is what keeps the media
    /// stack single: Fluxer's signalling ends at this type.
    #[must_use]
    pub fn token(&self) -> SfuToken {
        SfuToken {
            url: self.grant.endpoint.clone(),
            jwt: self.grant.token.clone(),
        }
    }

    /// What the instance's own pages say the call costs, in words.
    #[must_use]
    pub fn describe(&self) -> String {
        let region = self.grant.region.as_deref().unwrap_or("its own region");
        if self.e2e {
            format!("a call in {region}, end-to-end encrypted")
        } else {
            format!("a call in {region}")
        }
    }
}

/// What the media stack is handed to join: an endpoint and its token.
///
/// It is deliberately this small: it is the whole of what a Fluxer grant has in
/// common with a Matrix call's, and it is the only Fluxer type the LiveKit
/// session ever sees.
#[derive(Clone, PartialEq, Eq)]
pub struct SfuToken {
    /// The LiveKit endpoint.
    pub url: String,
    /// The token for it.
    pub jwt: String,
}

impl std::fmt::Debug for SfuToken {
    /// The token is a capability and prints as redacted.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SfuToken")
            .field("url", &self.url)
            .field("jwt", &"<redacted>")
            .finish()
    }
}

/// A LiveKit session, as Fluxer's voice layer joins one.
///
/// The media stack is injected rather than linked here, which is what keeps one
/// WebRTC across the whole window: a Fluxer call and a Matrix call open the same
/// kind of session, and this crate never depends on the vendor tree.
pub trait Media {
    /// Joins the session `token` names, and returns the handle to it.
    fn join(&self, token: &SfuToken) -> Result<Box<dyn Session>, Error>;
}

/// One joined call.
///
/// A session owns every track the call publishes. Turning the camera or the
/// screen share on adds one; turning it off drops it, so nothing holds a device
/// after the person stopped using it.
pub trait Session: Send {
    /// The people in the call, as their ids.
    fn participants(&self) -> Vec<String>;
    /// The voices that are audible, in the order they started.
    fn speakers(&self) -> Vec<String>;
    /// Starts or stops sending this account's camera.
    fn camera(&mut self, on: bool) -> Result<(), Error>;
    /// Starts or stops sharing this account's screen.
    fn screen_share(&mut self, on: bool) -> Result<(), Error>;
    /// Leaves, which releases the microphone and the tracks with it.
    fn leave(&mut self) -> Result<(), Error>;
}

/// A voice failure, as Fluxer's voice gateway names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The account may not join that channel.
    Permission(String),
    /// The instance did not answer in time.
    Timeout,
    /// The channel is full.
    Full {
        /// How many it holds.
        capacity: u32,
    },
    /// The account is already sending as many pictures or streams as it may.
    Limit {
        /// Which limit was reached.
        what: &'static str,
        /// How many are allowed.
        allowed: u32,
    },
    /// The account has not claimed or verified itself.
    Unverified,
    /// The instance requires end-to-end encryption, which Yapfast cannot give
    /// it: Fluxer's key is the server's.
    E2eeRequired,
    /// The others in the call have not agreed to peer-to-peer.
    P2pConsentRequired,
    /// The region is not one the instance uses.
    UnknownRegion(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Permission(why) => write!(f, "the call refused this account: {why}"),
            Self::Timeout => f.write_str("the call did not answer in time"),
            Self::Full { capacity } => write!(f, "the call is full: it holds {capacity}"),
            Self::Limit { what, allowed } => write!(f, "this account may send {allowed} {what}"),
            Self::Unverified => f.write_str("this account has to be verified to use voice"),
            Self::E2eeRequired => f.write_str(
                "this call requires end-to-end encryption, and Fluxer's key is the server's",
            ),
            Self::P2pConsentRequired => {
                f.write_str("the others in this call have not agreed to a peer-to-peer call")
            }
            Self::UnknownRegion(region) => write!(f, "{region} is not a region this instance uses"),
        }
    }
}

impl std::error::Error for Failure {}

/// Reads a voice gateway's error into a failure the window can show.
///
/// The codes are Fluxer's; one this build does not know becomes a permission
/// failure with the code in it, rather than a socket error nobody can act on.
pub fn failure_of(code: &str, message: &str) -> Failure {
    match code {
        "ACCESS_DENIED" | "MISSING_PERMISSIONS" => Failure::Permission(message.to_owned()),
        "VOICE_TIMEOUT" => Failure::Timeout,
        "VOICE_CHANNEL_FULL" => Failure::Full { capacity: 0 },
        "VOICE_E2EE_REQUIRED" => Failure::E2eeRequired,
        "VOICE_P2P_CONSENT_REQUIRED" => Failure::P2pConsentRequired,
        "VOICE_UNVERIFIED" => Failure::Unverified,
        "VIDEO_LIMIT_REACHED" => Failure::Limit {
            what: "pictures",
            allowed: 1,
        },
        "STREAM_LIMIT_REACHED" => Failure::Limit {
            what: "streams",
            allowed: 1,
        },
        other => Failure::Permission(format!("{other}: {message}")),
    }
}

/// Whether a call may fall back to peer-to-peer, which needs everyone's leave.
pub fn p2p_allowed(consented: bool, participants: usize) -> Result<bool, Failure> {
    if participants <= 1 {
        // Nothing to be peer-to-peer with.
        return Ok(false);
    }
    if !consented {
        return Err(Failure::P2pConsentRequired);
    }
    Ok(true)
}

/// Refuses a grant that names an endpoint other than the one discovered.
///
/// A grant is a capability: one that pointed elsewhere would carry the account's
/// token to a host the instance never published.
pub fn check_grant(grant: &Grant, discovered_host: &str) -> Result<(), Error> {
    let endpoint = grant
        .endpoint
        .split("://")
        .nth(1)
        .unwrap_or(&grant.endpoint);
    let host = endpoint.split(['/', ':', '?']).next().unwrap_or(endpoint);
    if host.is_empty() {
        return Err(Error::validation("the voice grant names no endpoint"));
    }
    if !host.eq_ignore_ascii_case(discovered_host)
        && !host.ends_with(&format!(".{discovered_host}"))
    {
        return Err(Error::capability(format!(
            "the voice grant points at {host}, not at {discovered_host}"
        )));
    }
    if grant.token.is_empty() {
        return Err(Error::validation("the voice grant has no token"));
    }
    Ok(())
}

/// A call, joined: the media session beside what the instance said of it.
pub struct Joined {
    /// What the instance answered with.
    pub answered: Answered,
    session: Box<dyn Session>,
}

impl std::fmt::Debug for Joined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Joined")
            .field("answered", &self.answered)
            .field("participants", &self.participants())
            .finish()
    }
}

impl Joined {
    /// Joins a call through the media stack, refusing first what the protocol
    /// refuses: an unencrypted answer to an encrypted call, and a grant that
    /// points at a host the instance never published.
    ///
    /// The stack is the same one a Matrix call uses, so a Fluxer call does not
    /// open a second WebRTC, a second microphone or a second speaker.
    pub fn join(
        answered: Answered,
        media: &dyn Media,
        discovered_host: &str,
    ) -> Result<Self, Error> {
        if answered.e2e {
            // The instance's own key is what it would call end-to-end
            // encryption; it is not, and joining would let the window claim
            // otherwise, so this is refused by name.
            return Err(Error::capability(Failure::E2eeRequired.to_string()));
        }
        check_grant(&answered.grant, discovered_host)?;
        let session = media.join(&answered.token())?;
        Ok(Self { answered, session })
    }

    /// The people in the call, as their ids.
    #[must_use]
    pub fn participants(&self) -> Vec<String> {
        self.session.participants()
    }

    /// The voices audible right now.
    #[must_use]
    pub fn speakers(&self) -> Vec<String> {
        self.session.speakers()
    }

    /// Starts or stops sending this account's camera.
    ///
    /// # Errors
    ///
    /// A session whose media stack cannot publish a camera says why, and the
    /// call stays joined with nothing published.
    pub fn set_camera(&mut self, on: bool) -> Result<(), Error> {
        self.session.camera(on)
    }

    /// Starts or stops sharing this account's screen.
    ///
    /// # Errors
    ///
    /// A session whose media stack cannot publish a screen share says why, and
    /// the call stays joined with nothing published.
    pub fn set_screen_share(&mut self, on: bool) -> Result<(), Error> {
        self.session.screen_share(on)
    }

    /// Leaves the call, releasing the microphone and every track with it.
    pub fn leave(mut self) -> Result<(), Error> {
        self.session.leave()
    }
}

/// A session's own state, which the window draws: joined, or gone with why.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Not in a call.
    #[default]
    Idle,
    /// Joining, with the grant's region when one arrived.
    Joining(Option<String>),
    /// In a call.
    Joined {
        /// The people in it.
        participants: Vec<String>,
    },
    /// Left, with the reason when it was not the person's own doing.
    Left(Option<String>),
}

impl State {
    /// Whether the window shows a call.
    #[must_use]
    pub const fn is_in_call(&self) -> bool {
        matches!(self, Self::Joining(_) | Self::Joined { .. })
    }
}

/// One joined call, as the window holds it.
#[derive(Default)]
pub struct Voice {
    joined: Option<Joined>,
    state: State,
    /// Everyone whose consent a peer-to-peer call needs, and whether each said
    /// yes. Kept per call, so a second call starts from nothing.
    consent: std::collections::HashMap<String, bool>,
}

impl Voice {
    /// A voice with no call.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Where the call is.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// Says whether one person agreed to a peer-to-peer call.
    pub fn consent(&mut self, user: &str, agreed: bool) {
        self.consent.insert(user.to_owned(), agreed);
    }

    /// Whether everyone in the call has agreed.
    #[must_use]
    pub fn everyone_consented(&self, participants: &[String]) -> bool {
        !participants.is_empty()
            && participants
                .iter()
                .all(|user| self.consent.get(user).copied().unwrap_or(false))
    }

    /// Joins a call, and keeps the session.
    pub fn join(
        &mut self,
        answered: Answered,
        media: &dyn Media,
        discovered_host: &str,
    ) -> Result<(), Error> {
        self.state = State::Joining(answered.grant.region.clone());
        match Joined::join(answered, media, discovered_host) {
            Ok(joined) => {
                let participants = joined.participants();
                self.joined = Some(joined);
                self.state = State::Joined { participants };
                Ok(())
            }
            Err(error) => {
                self.state = State::Left(Some(error.to_string()));
                Err(error)
            }
        }
    }

    /// The people in the call, refreshed from the session.
    pub fn refresh(&mut self) {
        if let Some(joined) = &self.joined {
            self.state = State::Joined {
                participants: joined.participants(),
            };
        }
    }

    /// Leaves, and says nothing was left behind.
    pub fn leave(&mut self) -> Result<(), Error> {
        let Some(joined) = self.joined.take() else {
            self.state = State::Idle;
            return Ok(());
        };
        self.consent.clear();
        let result = joined.leave();
        self.state = State::Left(result.as_ref().err().map(ToString::to_string));
        result
    }
}

/// A media stack kept as one, shared by every account and every network.
pub type Shared = Arc<dyn Media>;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    #[test]
    fn a_grant_reads_and_keeps_its_region() {
        let grant: Grant = serde_json::from_value(json!({
            "endpoint": "wss://livekit.fluxer.com",
            "token": "grant-token",
            "region": "eu-west",
        }))
        .unwrap();
        assert_eq!(grant.region.as_deref(), Some("eu-west"));
        assert!(check_grant(&grant, "fluxer.com").is_ok());
        // A subdomain of the discovered host is the instance's own.
        assert!(check_grant(&grant, "livekit.fluxer.com").is_ok());

        let plain: Grant =
            serde_json::from_value(json!({"endpoint": "wss://x", "token": "t"})).unwrap();
        assert_eq!(plain.region, None);
        assert!(serde_json::from_value::<Grant>(json!({"token": "t"})).is_err());
    }

    #[test]
    fn a_grant_that_points_elsewhere_is_refused() {
        let elsewhere = Grant {
            endpoint: "wss://evil.example/live".to_owned(),
            token: "grant-token".to_owned(),
            region: None,
        };
        let error = check_grant(&elsewhere, "fluxer.com").expect_err("another host");
        assert!(error.to_string().contains("evil.example"));
        assert!(
            check_grant(
                &Grant {
                    endpoint: "wss://fluxer.com.evil.example".to_owned(),
                    ..elsewhere.clone()
                },
                "fluxer.com"
            )
            .is_err()
        );
        assert!(
            check_grant(
                &Grant {
                    token: String::new(),
                    ..elsewhere.clone()
                },
                "fluxer.com"
            )
            .is_err()
        );
        assert!(
            check_grant(
                &Grant {
                    endpoint: String::new(),
                    ..elsewhere
                },
                "fluxer.com"
            )
            .is_err()
        );
    }

    #[test]
    fn a_call_the_instance_calls_e2ee_is_refused_rather_than_claimed() {
        let failure = failure_of("VOICE_E2EE_REQUIRED", "this call is encrypted");
        assert_eq!(failure, Failure::E2eeRequired);
        assert!(failure.to_string().contains("the server's"));
        let answered = Answered {
            grant: Grant {
                endpoint: "wss://livekit.fluxer.com".to_owned(),
                token: "grant-token-xyz".to_owned(),
                region: None,
            },
            e2e: false,
            peer_to_peer: false,
            transport_key: Some("key".to_owned()),
        };
        assert!(!answered.e2e);
        assert!(answered.describe().contains("its own region"));
        assert!(!answered.describe().contains("end-to-end"));
        assert!(
            Answered {
                e2e: true,
                ..answered.clone()
            }
            .describe()
            .contains("end-to-end")
        );
        // And the token, which the media stack takes, prints no capability.
        let token = answered.token();
        assert_eq!(token.jwt, "grant-token-xyz");
        assert!(!format!("{token:?}").contains("grant-token-xyz"));
        assert!(format!("{token:?}").contains("<redacted>"));
    }

    #[test]
    fn a_session_opens_through_the_one_media_stack() {
        struct Stack {
            joined: Mutex<Vec<SfuToken>>,
        }
        struct JoinedCall;
        impl Session for JoinedCall {
            fn participants(&self) -> Vec<String> {
                vec!["10".to_owned(), "11".to_owned()]
            }
            fn speakers(&self) -> Vec<String> {
                vec!["10".to_owned()]
            }
            fn camera(&mut self, _on: bool) -> Result<(), Error> {
                Ok(())
            }
            fn screen_share(&mut self, _on: bool) -> Result<(), Error> {
                Ok(())
            }
            fn leave(&mut self) -> Result<(), Error> {
                Ok(())
            }
        }
        impl Media for Stack {
            fn join(&self, token: &SfuToken) -> Result<Box<dyn Session>, Error> {
                self.joined.lock().expect("a lock").push(token.clone());
                Ok(Box::new(JoinedCall))
            }
        }
        let stack = Stack {
            joined: Mutex::new(Vec::new()),
        };
        let answered = Answered {
            grant: Grant {
                endpoint: "wss://livekit.fluxer.com".to_owned(),
                token: "grant".to_owned(),
                region: Some("eu-west".to_owned()),
            },
            e2e: false,
            peer_to_peer: false,
            transport_key: None,
        };
        let mut voice = Voice::new();
        assert_eq!(voice.state(), &State::Idle);
        voice
            .join(answered.clone(), &stack, "fluxer.com")
            .expect("a call");
        assert_eq!(
            voice.state(),
            &State::Joined {
                participants: vec!["10".to_owned(), "11".to_owned()]
            }
        );
        assert!(voice.state().is_in_call());
        // The stack was handed the grant as it is, once. The lock is dropped
        // before the call is left, since a test that held it would deadlock.
        {
            let joined = stack.joined.lock().expect("a lock");
            assert_eq!(joined.len(), 1);
            assert_eq!(joined[0].url, "wss://livekit.fluxer.com");
        }

        voice.leave().expect("left");
        assert_eq!(voice.state(), &State::Left(None));

        // A call the instance says is end-to-end never reaches the stack at all.
        let encrypted = Answered {
            e2e: true,
            ..answered
        };
        assert!(voice.join(encrypted, &stack, "fluxer.com").is_err());
        assert_eq!(stack.joined.lock().expect("a lock").len(), 1);
        assert!(matches!(voice.state(), State::Left(Some(_))));
    }

    #[test]
    fn a_peer_to_peer_call_needs_everyones_leave() {
        let mut voice = Voice::new();
        assert!(!voice.everyone_consented(&["10".to_owned(), "11".to_owned()]));
        voice.consent("10", true);
        assert!(!voice.everyone_consented(&["10".to_owned(), "11".to_owned()]));
        voice.consent("11", true);
        assert!(voice.everyone_consented(&["10".to_owned(), "11".to_owned()]));
        // Nobody to be peer-to-peer with is not a consensus.
        assert!(!voice.everyone_consented(&[]));
        assert_eq!(p2p_allowed(true, 1), Ok(false));
        assert_eq!(p2p_allowed(true, 2), Ok(true));
        assert_eq!(p2p_allowed(false, 2), Err(Failure::P2pConsentRequired));
    }

    #[test]
    fn every_voice_failure_has_a_sentence() {
        for (code, expected) in [
            ("ACCESS_DENIED", Failure::Permission("no".to_owned())),
            ("VOICE_TIMEOUT", Failure::Timeout),
            ("VOICE_CHANNEL_FULL", Failure::Full { capacity: 0 }),
            ("VOICE_P2P_CONSENT_REQUIRED", Failure::P2pConsentRequired),
            ("VOICE_UNVERIFIED", Failure::Unverified),
            (
                "VIDEO_LIMIT_REACHED",
                Failure::Limit {
                    what: "pictures",
                    allowed: 1,
                },
            ),
            (
                "STREAM_LIMIT_REACHED",
                Failure::Limit {
                    what: "streams",
                    allowed: 1,
                },
            ),
        ] {
            assert_eq!(failure_of(code, "no"), expected, "{code}");
            assert!(!failure_of(code, "no").to_string().is_empty());
        }
        let unknown = failure_of("SOMETHING_NEW", "try later");
        assert!(unknown.to_string().contains("SOMETHING_NEW"));
    }

    #[test]
    fn an_ice_server_prints_without_its_credentials() {
        let server: IceServer = serde_json::from_value(json!({
            "urls": ["stun:stun.example:3478"],
            "username": "user",
            "credential": "password",
        }))
        .unwrap();
        let redacted = server.redacted();
        assert_eq!(redacted.username.as_deref(), Some("<redacted>"));
        assert_eq!(redacted.credential.as_deref(), Some("<redacted>"));
        assert_eq!(redacted.urls, server.urls);
        assert!(!format!("{redacted:?}").contains("password"));
        let plain: IceServer = serde_json::from_value(json!({"urls": ["stun:x"]})).unwrap();
        assert_eq!(plain.redacted(), plain);
    }

    #[test]
    fn a_voice_state_says_whether_anyone_can_hear_it() {
        let listening: VoiceState = serde_json::from_value(json!({
            "channel_id": "2",
            "user_id": "10",
            "self_mute": true,
        }))
        .unwrap();
        assert!(listening.is_in_call());
        assert!(!listening.is_audible());
        let talking: VoiceState = serde_json::from_value(json!({"channel_id": "2"})).unwrap();
        assert!(talking.is_audible());
        let server_muted: VoiceState =
            serde_json::from_value(json!({"channel_id": "2", "mute": true})).unwrap();
        assert!(!server_muted.is_audible());
        let left: VoiceState = serde_json::from_value(json!({})).unwrap();
        assert!(!left.is_in_call());
    }

    #[test]
    fn a_call_reads_with_what_it_requires() {
        let call: Call = serde_json::from_value(json!({"channel_id": "2"})).unwrap();
        assert!(call.participants.is_empty());
        assert!(serde_json::from_value::<Call>(json!({})).is_err());
    }
}
