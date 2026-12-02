//! What goes wrong talking to Fluxer, and how to keep a secret out of a log.

use std::fmt;

/// A Fluxer failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The request never reached the instance.
    Transport(String),
    /// The instance answered with a status the call does not expect.
    Status {
        /// The HTTP status.
        status: u16,
        /// What the instance said about it.
        message: String,
    },
    /// The instance answered, but not with what was asked for.
    Api(String),
    /// Something Yapfast built is not a valid Fluxer value.
    Validation(String),
    /// The account is not allowed to do this on that instance.
    Capability(String),
    /// Fluxer has no such thing, or Yapfast does not yet.
    Unsupported(String),
    /// The instance, or the account, is over its rate limit.
    RateLimited {
        /// How long the instance asked to be left alone, in milliseconds.
        retry_after_ms: u64,
        /// Whether the whole instance, not one bucket, is over it.
        global: bool,
    },
    /// The session token is no longer good, and the account must sign in again.
    AuthExpired,
    /// The operation needs an ALTCHA solution: the instance published this
    /// challenge, exactly as it sent it, and the request is repeated with the
    /// answer.
    CaptchaRequired(Box<serde_json::Value>),
    /// The operation needs sudo mode: a password or a fresh single sign-on.
    SudoRequired,
    /// A Gateway frame decompressed to more than this build will hold.
    FrameTooLarge(usize),
}

impl Error {
    /// A request that could not be sent or read.
    pub fn transport(message: impl Into<String>) -> Self {
        Self::Transport(message.into())
    }

    /// An answer the call does not expect.
    pub fn status(status: u16, message: impl Into<String>) -> Self {
        Self::Status {
            status,
            message: message.into(),
        }
    }

    /// An answer that was not what was asked for.
    pub fn api(message: impl Into<String>) -> Self {
        Self::Api(message.into())
    }

    /// A value that is not a Fluxer value.
    pub fn validation(message: impl Into<String>) -> Self {
        Self::Validation(message.into())
    }

    /// Something the account may not do.
    pub fn capability(message: impl Into<String>) -> Self {
        Self::Capability(message.into())
    }

    /// Something Fluxer, or Yapfast, does not offer.
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::Unsupported(message.into())
    }

    /// A frame that is larger than the bound.
    pub fn ability_frame(limit: usize) -> Self {
        Self::FrameTooLarge(limit)
    }

    /// Whether trying the same request again, later, could work.
    #[must_use]
    pub const fn is_retryable(&self) -> bool {
        matches!(self, Self::Transport(_) | Self::RateLimited { .. })
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(why) => write!(f, "Fluxer could not be reached: {why}"),
            Self::Status { status, message } => {
                write!(f, "Fluxer answered {status}: {message}")
            }
            Self::Api(why) => write!(f, "Fluxer's answer was not expected: {why}"),
            Self::Validation(why) => write!(f, "not a Fluxer value: {why}"),
            Self::Capability(why) => write!(f, "Fluxer does not allow this: {why}"),
            Self::Unsupported(why) => write!(f, "Fluxer has no such thing: {why}"),
            Self::RateLimited {
                retry_after_ms,
                global,
            } => {
                let scope = if *global {
                    "the instance"
                } else {
                    "this bucket"
                };
                write!(f, "{scope} is rate limited for {retry_after_ms} ms")
            }
            Self::AuthExpired => f.write_str("the Fluxer session has expired"),
            Self::CaptchaRequired(_) => {
                f.write_str("this instance asked for a CAPTCHA Yapfast could not solve")
            }
            Self::SudoRequired => f.write_str("Fluxer asked for sudo mode"),
            Self::FrameTooLarge(limit) => {
                write!(f, "a Gateway frame is larger than {limit} bytes")
            }
        }
    }
}

impl std::error::Error for Error {}

/// A token or a password, which must never print itself.
///
/// `Debug` says only that it is redacted: a `#[derive(Debug)]` on anything that
/// holds one of these is safe.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Secret(Vec<u8>);

impl Secret {
    /// Keeps a secret.
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into().into_bytes())
    }

    /// The secret itself, to send to Fluxer and nowhere else.
    ///
    /// # Panics
    ///
    /// Never: the bytes came from a `String` and only `wipe` writes to them.
    #[must_use]
    pub fn expose(&self) -> &str {
        core::str::from_utf8(&self.0).unwrap_or_default()
    }

    /// Whether there is a secret to send.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Overwrites the secret in place, then forgets its length.
    ///
    /// Zeroing the bytes it already owns, rather than dropping them, is the
    /// part that matters: the copy handed to the allocator has no token in it.
    pub fn wipe(&mut self) {
        self.0.fill(0);
        self.0.clear();
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.wipe();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_does_not_print_itself() {
        let secret = Secret::new("hunter2");
        assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
        assert!(!format!("{secret:?}").contains("hunter2"));
        assert_eq!(secret.expose(), "hunter2");
        assert_eq!(format!("{:?}", Secret::new("")), "Secret(<redacted>)");
        assert_eq!(format!("{:?}", vec![secret]), "[Secret(<redacted>)]");
    }

    #[test]
    fn a_secret_is_overwritten_when_it_goes() {
        let mut secret = Secret::new("token");
        secret.wipe();
        assert!(secret.expose().is_empty());
        assert!(secret.is_empty());
    }

    #[test]
    fn an_error_says_what_went_wrong() {
        assert_eq!(
            Error::transport("timeout").to_string(),
            "Fluxer could not be reached: timeout"
        );
        assert_eq!(
            Error::status(404, "gone").to_string(),
            "Fluxer answered 404: gone"
        );
        assert_eq!(
            Error::validation("empty").to_string(),
            "not a Fluxer value: empty"
        );
        assert_eq!(
            Error::unsupported("voices").to_string(),
            "Fluxer has no such thing: voices"
        );
        assert_eq!(
            Error::capability("banned").to_string(),
            "Fluxer does not allow this: banned"
        );
        assert_eq!(
            Error::api("bad json").to_string(),
            "Fluxer's answer was not expected: bad json"
        );
        assert_eq!(
            Error::RateLimited {
                retry_after_ms: 900,
                global: true
            }
            .to_string(),
            "the instance is rate limited for 900 ms"
        );
        assert_eq!(
            Error::RateLimited {
                retry_after_ms: 5,
                global: false
            }
            .to_string(),
            "this bucket is rate limited for 5 ms"
        );
        assert!(Error::transport("x").is_retryable());
        assert!(!Error::AuthExpired.is_retryable());
        let _: &dyn std::error::Error = &Error::api("bad json");
    }
}
