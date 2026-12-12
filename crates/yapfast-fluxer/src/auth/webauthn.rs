//! WebAuthn, as Fluxer asks for it: what the instance sends, and what the
//! platform's authenticator answers.
//!
//! Yapfast does not implement an authenticator. It asks the operating system
//! for one, which is what the person enrolled their key with, so the answer
//! here is the exact shape the platform's own API takes: base64url fields, a
//! challenge and an allow-list, and nothing interpreted on the way.
//!
//! The signing and the user verification happen in the platform's own process,
//! which is the only place they can happen without Yapfast ever holding the
//! key.

use base64_shim::decode;
use serde::{Deserialize, Serialize};

use crate::error::Error;

/// The challenge an instance sends for a sign-in's second factor.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Challenge {
    /// The challenge to sign, base64url, without padding.
    pub challenge: String,
    /// The relying party's id, which the key was registered with.
    pub rp_id: String,
    /// The fingerprints of the keys this account may use.
    #[serde(default)]
    pub allow_credentials: Vec<AllowedCredential>,
    /// How long the challenge is good for, in milliseconds.
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// Whether the person must be verified as themselves, not only present.
    #[serde(default)]
    pub user_verification: UserVerification,
}

/// One key this account may sign in with.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AllowedCredential {
    /// The key's id, base64url.
    pub id: String,
    /// The transports it may be reached over, as the instance names them.
    #[serde(default)]
    pub transports: Vec<String>,
}

/// How much the instance wants the person verified.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum UserVerification {
    /// Either way.
    #[default]
    Preferred,
    /// A fingerprint, a PIN or a password, as the platform offers.
    Required,
    /// Presence alone.
    Discouraged,
}

/// What the platform is asked for, in the shape its own API takes.
///
/// The field names are the platform's: a window hands this to the system as it
/// stands, so a typo here is a build error rather than a challenge that quietly
/// never reaches a key.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub struct Request {
    /// The challenge to sign, base64url.
    pub challenge: String,
    /// The relying party's id.
    pub rp_id: String,
    /// The keys the account may use.
    pub allow_credentials: Vec<AllowedCredential>,
    /// How long to wait, in milliseconds.
    pub timeout_ms: u64,
    /// How much verification is wanted.
    pub user_verification: UserVerification,
}

impl Request {
    /// What to ask the platform for, given the instance's challenge.
    ///
    /// The challenge is decoded and checked here: a challenge that is not
    /// base64url is refused before the platform is asked anything, since an
    /// answer to a malformed challenge is worthless.
    pub fn of(challenge: &Challenge) -> Result<Self, Error> {
        if challenge.challenge.is_empty() {
            return Err(Error::validation("the WebAuthn challenge is empty"));
        }
        if !is_base64url(&challenge.challenge) {
            return Err(Error::validation("the WebAuthn challenge is not base64url"));
        }
        if challenge.rp_id.is_empty() {
            return Err(Error::validation("the WebAuthn challenge names no rp_id"));
        }
        for credential in &challenge.allow_credentials {
            if credential.id.is_empty() || !is_base64url(&credential.id) {
                return Err(Error::validation("a WebAuthn key's id is not base64url"));
            }
        }
        Ok(Self {
            challenge: challenge.challenge.clone(),
            rp_id: challenge.rp_id.clone(),
            allow_credentials: challenge.allow_credentials.clone(),
            // A challenge the instance gives no life to is good for the
            // platform's own default rather than forever.
            timeout_ms: challenge.timeout_ms.unwrap_or(60_000),
            user_verification: challenge.user_verification,
        })
    }
}

/// What the platform answered.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Assertion {
    /// The key's id, base64url.
    pub id: String,
    /// The raw id, base64url.
    pub raw_id: String,
    /// The type, which is `public-key`.
    #[serde(rename = "type")]
    pub kind: String,
    /// The signed answer.
    pub response: Response,
}

/// The signed part of what the platform answered.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Response {
    /// The authenticator's data, base64url.
    pub authenticator_data: String,
    /// The instance's challenge, as it was signed, base64url.
    pub client_data_json: String,
    /// The signature over both, base64url.
    pub signature: String,
    /// The key's own id, base64url.
    #[serde(default)]
    pub user_handle: Option<String>,
}

impl Assertion {
    /// Whether this answer is to this challenge, and is shaped as one.
    ///
    /// The signature itself is the instance's to check: it is the one that
    /// enrolled the key. What is checked here is that the answer names the
    /// challenge it was asked for and carries the parts a signature needs, so a
    /// platform's answer for another challenge never reaches the instance as if
    /// it were this one's.
    pub fn is_for(&self, request: &Request) -> bool {
        if self.kind != "public-key"
            || !request
                .allow_credentials
                .iter()
                .any(|allowed| allowed.id == self.id)
                && !request.allow_credentials.is_empty()
        {
            return false;
        }
        let Some(client_data) = decode(&self.response.client_data_json) else {
            return false;
        };
        let Ok(client_data) = serde_json::from_slice::<ClientData>(&client_data) else {
            return false;
        };
        client_data.ty == "webauthn.get"
            && client_data.challenge == request.challenge
            && !self.response.signature.is_empty()
            && !self.response.authenticator_data.is_empty()
    }

    /// The story the instance is told, as its own API takes it.
    ///
    /// The field names are Fluxer's: the credential's id and the client data,
    /// base64url, and nothing re-encoded on the way.
    pub fn body(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "rawId": self.raw_id,
            "type": self.kind,
            "response": {
                "authenticatorData": self.response.authenticator_data,
                "clientDataJSON": self.response.client_data_json,
                "signature": self.response.signature,
                "userHandle": self.response.user_handle,
            },
        })
    }
}

/// The client data the platform signed.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct ClientData {
    /// Always `webauthn.get` for a sign-in.
    #[serde(rename = "type")]
    ty: String,
    /// The challenge, as it was given.
    challenge: String,
    /// The origin the request came from.
    #[serde(default)]
    origin: String,
}

/// Whether a string is base64url, without padding.
fn is_base64url(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

/// base64url, which the platform's own API uses and the instance expects.
mod base64_shim {
    /// Decodes, refusing padding and anything outside the alphabet.
    pub fn decode(text: &str) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(text.len() * 3 / 4);
        let mut buffer = 0u32;
        let mut bits = 0u32;
        for byte in text.bytes() {
            let value = match byte {
                b'A'..=b'Z' => byte - b'A',
                b'a'..=b'z' => byte - b'a' + 26,
                b'0'..=b'9' => byte - b'0' + 52,
                b'-' => 62,
                b'_' => 63,
                _ => return None,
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// base64url without padding, which is what the platform's own answer
    /// carries: the crate only ever decodes one, so the encoder is here.
    fn encode(bytes: &[u8]) -> String {
        const TABLE: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
        for chunk in bytes.chunks(3) {
            let value = (u32::from(chunk[0]) << 16)
                | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
                | u32::from(*chunk.get(2).unwrap_or(&0));
            for index in 0..4 {
                if index <= chunk.len() {
                    out.push(char::from(
                        TABLE[((value >> (18 - 6 * index)) & 0x3f) as usize],
                    ));
                }
            }
        }
        out
    }

    fn challenge() -> Challenge {
        Challenge {
            challenge: "AAECAwQFBgc".to_owned(),
            rp_id: "fluxer.com".to_owned(),
            allow_credentials: vec![AllowedCredential {
                id: "AAAA".to_owned(),
                transports: vec!["internal".to_owned()],
            }],
            timeout_ms: Some(30_000),
            user_verification: UserVerification::Required,
        }
    }

    fn assertion(client_data: &str, id: &str) -> Assertion {
        Assertion {
            id: id.to_owned(),
            raw_id: id.to_owned(),
            kind: "public-key".to_owned(),
            response: Response {
                authenticator_data: "AAAA".to_owned(),
                client_data_json: client_data.to_owned(),
                signature: "AAAA".to_owned(),
                user_handle: None,
            },
        }
    }

    fn client_data(challenge: &str) -> String {
        encode(
            serde_json::to_vec(&json!({
                "type": "webauthn.get",
                "challenge": challenge,
                "origin": "https://fluxer.com",
            }))
            .expect("JSON")
            .as_slice(),
        )
    }

    #[test]
    fn a_request_is_the_platform_s_own_shape() {
        let request = Request::of(&challenge()).expect("a request");
        assert_eq!(request.rp_id, "fluxer.com");
        assert_eq!(request.timeout_ms, 30_000);
        assert_eq!(request.user_verification, UserVerification::Required);
        let written = serde_json::to_value(&request).expect("JSON");
        assert_eq!(written["rp_id"], "fluxer.com");
        assert_eq!(written["allow_credentials"][0]["id"], "AAAA");
        // A challenge with no life of its own gets the platform's default.
        let quick = Request::of(&Challenge {
            timeout_ms: None,
            ..challenge()
        })
        .expect("a request");
        assert_eq!(quick.timeout_ms, 60_000);
    }

    #[test]
    fn a_challenge_that_is_not_base64url_is_refused_before_the_platform_is_asked() {
        let bad = Challenge {
            challenge: "not base64!".to_owned(),
            ..challenge()
        };
        assert!(Request::of(&bad).is_err());
        let empty = Challenge {
            challenge: String::new(),
            ..challenge()
        };
        assert!(Request::of(&empty).is_err());
        let no_rp = Challenge {
            rp_id: String::new(),
            ..challenge()
        };
        assert!(Request::of(&no_rp).is_err());
        let bad_id = Challenge {
            allow_credentials: vec![AllowedCredential {
                id: "AAAA=".to_owned(),
                transports: Vec::new(),
            }],
            ..challenge()
        };
        assert!(Request::of(&bad_id).is_err());
    }

    #[test]
    fn an_answer_is_taken_when_it_names_this_challenge_and_this_key() {
        let request = Request::of(&challenge()).expect("a request");
        let good = assertion(&client_data("AAECAwQFBgc"), "AAAA");
        assert!(good.is_for(&request));
        // Another challenge's answer is not this one's.
        let other = assertion(&client_data("BwcGBQQDAgE"), "AAAA");
        assert!(!other.is_for(&request));
        // Another key's answer is not either.
        let unknown = assertion(&client_data("AAECAwQFBgc"), "BBBB");
        assert!(!unknown.is_for(&request));
        // A challenge that is not `webauthn.get`, or not JSON, or a raw shape.
        let wrong = encode(
            serde_json::to_vec(&json!({"type": "webauthn.create", "challenge": "AAECAwQFBgc"}))
                .unwrap()
                .as_slice(),
        );
        assert!(!assertion(&wrong, "AAAA").is_for(&request));
        assert!(!assertion("not base64url!", "AAAA").is_for(&request));
        let mut unsigned = assertion(&client_data("AAECAwQFBgc"), "AAAA");
        unsigned.response.signature.clear();
        assert!(!unsigned.is_for(&request));
    }

    #[test]
    fn the_body_is_what_the_instance_reads() {
        let _request = Request::of(&challenge()).expect("a request");
        let answer = assertion(&client_data("AAECAwQFBgc"), "AAAA");
        let body = answer.body();
        assert_eq!(body["id"], "AAAA");
        assert_eq!(body["rawId"], "AAAA");
        assert_eq!(body["type"], "public-key");
        assert_eq!(body["response"]["signature"], "AAAA");
        assert_eq!(
            body["response"]["clientDataJSON"],
            answer.response.client_data_json
        );
        assert!(body["response"]["userHandle"].is_null());
        // And a key with no allow-list is not refused for having none.
        let open = Request::of(&Challenge {
            allow_credentials: Vec::new(),
            ..challenge()
        })
        .expect("a request");
        assert!(assertion(&client_data("AAECAwQFBgc"), "ZZZZ").is_for(&open));
    }

    #[test]
    fn base64url_round_trips_and_refuses_padding_and_foreign_bytes() {
        for bytes in [
            b"".as_slice(),
            b"f",
            b"fo",
            b"foo",
            b"foob",
            &[0u8, 255, 254, 1],
        ] {
            let text = encode(bytes);
            assert!(
                !text.contains('='),
                "padding is not part of the platform's shape"
            );
            assert_eq!(base64_shim::decode(&text).as_deref(), Some(bytes));
        }
        assert_eq!(base64_shim::decode(""), Some(Vec::new()));
        assert_eq!(base64_shim::decode("AA=="), None);
        assert_eq!(base64_shim::decode("AA+/"), None);
    }
}
