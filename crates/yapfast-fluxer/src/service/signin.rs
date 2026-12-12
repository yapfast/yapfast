//! Signing in to an instance: from what a person typed to a stored session.
//!
//! This is the piece that turns a password into an account. It reads the
//! instance's discovery document, checks the origin and every redirect against
//! the address policy, posts the credentials through a client of its own — so a
//! sign-in has its own rate limits and shares nothing with any running account
//! — and reports what came back.
//!
//! Nothing here sleeps and nothing here keeps a password: [`SignIn::spend`]
//! takes the password by value and drops it before it returns, whichever way
//! the instance answered.

use serde_json::Value;

use crate::auth::{Flow, LoginIdentity, LoginOutcome, LoginRequest, MfaChallenge, Session};
use crate::client::Client;
use crate::error::{Error, Secret};
use crate::http::rate_limit::Limiter;
use crate::http::{Bounds, Session as Headers, Transport};
use crate::id::{FluxerAccountId, FluxerAccountKey, FluxerUserId};
use crate::instance::{AddressPolicy, Discovered, Origin, Resolver, discover};

/// What a finished sign-in produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIn {
    /// The session the instance issued.
    pub session: Session,
    /// The account's own user id there, as Fluxer numbers it.
    pub user: String,
    /// The name to show beside the account.
    pub name: String,
    /// The origin, normalised, which is what an account stores.
    pub origin: String,
}

/// Where a sign-in has got to, with what to show for it.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// The instance described itself and is waiting for a password.
    Ready {
        /// What the instance published about itself.
        discovered: Box<Discovered>,
    },
    /// A second factor is needed before the sign-in can go on.
    Mfa(MfaChallenge),
    /// Signed in, with the session to keep.
    SignedIn(Box<SignedIn>),
    /// Something went wrong, with what to show the person.
    Failed(String),
}

/// Why a sign-in cannot go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The instance's address, or one of its redirects, is not allowed.
    Address(String),
    /// The instance could not describe itself.
    Discovery(String),
    /// There is no such operation in this build, which would be a bug.
    Unsupported(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Address(why) | Self::Discovery(why) | Self::Unsupported(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Refusal {}

/// A sign-in under way at one instance.
pub struct SignIn {
    origin: Origin,
    discovered: Discovered,
    flow: Flow,
    /// The ticket a password answered with when a second factor is needed,
    /// which the code is sent with.
    ticket: Option<Secret>,
}

impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The flow holds no password — `LoginRequest` drops it — so the whole
        // object is safe to print.
        f.debug_struct("SignIn")
            .field("origin", &self.origin)
            .field("flow", &self.flow)
            .finish()
    }
}

impl SignIn {
    /// Reads `origin`'s discovery document, which decides whether a sign-in can
    /// be attempted at all.
    ///
    /// The origin is checked against `policy` before anything is fetched, and
    /// every redirect hop is checked the same way, so an instance that redirects
    /// to a private address or another scheme is refused rather than signed in
    /// to.
    pub fn start(
        typed: &str,
        policy: AddressPolicy,
        allow_local: bool,
        transport: &dyn crate::instance::DiscoveryTransport,
        resolver: &dyn Resolver,
        bounds: &crate::instance::Bounds,
    ) -> Result<Self, Refusal> {
        // A local instance is only allowed when the caller asks for one *and*
        // the policy already permits it, so a caller cannot widen the policy.
        let policy = AddressPolicy {
            allow_local: allow_local && policy.allow_local,
        };
        let origin =
            Origin::parse(typed, policy).map_err(|error| Refusal::Address(error.to_string()))?;
        let discovered = discover(&origin, transport, resolver, policy, bounds)
            .map_err(|error| Refusal::Discovery(error.to_string()))?;
        Ok(Self {
            flow: Flow::start(discovered.clone()),
            origin,
            discovered,
            ticket: None,
        })
    }

    /// Resumes a sign-in that was already signed in, which a restart needs to
    /// keep the session it has.
    #[must_use]
    pub fn resumed(origin: Origin, discovered: Discovered, session: Session) -> Self {
        Self {
            origin,
            discovered,
            flow: Flow::SignedIn { session },
            ticket: None,
        }
    }

    /// The instance's origin, normalised.
    #[must_use]
    pub fn origin(&self) -> &Origin {
        &self.origin
    }

    /// What the instance published about itself.
    #[must_use]
    pub const fn discovered(&self) -> &Discovered {
        &self.discovered
    }

    /// Where the sign-in has got to.
    #[must_use]
    pub fn step(&self) -> Step {
        match &self.flow {
            Flow::Start { discovered } => Step::Ready {
                discovered: discovered.clone(),
            },
            Flow::Mfa { challenge, .. } => Step::Mfa(challenge.clone()),
            Flow::SignedIn { session } => Step::SignedIn(Box::new(SignedIn {
                session: session.clone(),
                // The account's own id comes from `name_itself`, which is the
                // only call that can know it.
                user: String::new(),
                name: String::new(),
                origin: self.origin.to_string(),
            })),
            Flow::Failed(reason) => Step::Failed(reason.clone()),
            Flow::Cancelled => Step::Failed("the sign-in was cancelled".to_owned()),
            Flow::SigningIn { .. } => Step::Failed("this sign-in is already under way".to_owned()),
            Flow::Sso { .. } => Step::Failed(
                "this instance signs in through a browser, which Yapfast cannot complete for you"
                    .to_owned(),
            ),
            Flow::Captcha { .. } => Step::Failed(
                "this instance asks for a CAPTCHA before it signs anyone in".to_owned(),
            ),
        }
    }

    /// Spends a password on the instance.
    ///
    /// `captcha` is a solved ALTCHA token, when the instance asked for one, and
    /// `mfa` a code, when that is what is missing. The password is dropped
    /// before this returns.
    pub fn spend(
        &mut self,
        password: Secret,
        identity: &str,
        captcha: Option<Secret>,
        mfa: Option<Secret>,
        transport: &dyn Transport,
    ) -> Result<Step, Error> {
        let parsed = match LoginIdentity::parse(identity, self.discovered.features.account_identity)
        {
            Ok(parsed) => parsed,
            Err(error) => {
                // The password is dropped here rather than sent to an instance
                // that would only refuse it.
                drop(password);
                self.flow = self.flow.failed(error.to_string());
                return Ok(Step::Failed(error.to_string()));
            }
        };
        // Into the state a password is spent from: an instance whose CAPTCHA
        // this build cannot answer is refused here, before a password is ever
        // sent anywhere. Keeping the state matters as much as asking for it --
        // `answered` refuses a reply the flow did not ask for, and a flow left
        // on `Start` would refuse the instance's own yes.
        self.flow = match self.flow.begin(parsed.clone()) {
            Ok(begun) => begun,
            Err(error) => {
                drop(password);
                self.flow = self.flow.failed(error.to_string());
                return Ok(Step::Failed(error.to_string()));
            }
        };
        // The flow the request was made from, which is what `answered` checks
        // the instance's reply against.
        let flow = self.flow.clone();

        let mut request = LoginRequest::new(&parsed, password);
        if let Some(token) = captcha {
            request = request.with_captcha(token);
        }
        if let Some(code) = mfa {
            request = request.with_mfa(code);
        }
        let body = request.json();
        drop(request);

        let (answered, ticket) = self.post(&body, transport)?;
        self.ticket = ticket;
        self.settle(flow, answered)
    }

    /// Sends a code from an authenticator app, or a backup code, with the
    /// ticket the password answered with.
    ///
    /// A code the instance refuses leaves the sign-in waiting for another,
    /// so a typo doesn't mean typing the password again.
    pub fn spend_code(&mut self, code: Secret, transport: &dyn Transport) -> Result<Step, Error> {
        let (Flow::Mfa { .. }, Some(ticket)) = (&self.flow, &self.ticket) else {
            return Ok(Step::Failed(
                "this sign-in isn't waiting for a code".to_owned(),
            ));
        };
        let body = serde_json::json!({
            "code": code.expose().trim(),
            "ticket": ticket.expose(),
        });
        drop(code);
        let answer = self.send_to("POST /v1/auth/login/mfa/totp", &body, transport, None);
        // The instance refuses a wrong code as a bad request.
        if let Err(Error::Status { status: 400, .. } | Error::AuthExpired) = &answer {
            return Ok(Step::Failed("That code didn't work. Try again.".to_owned()));
        }
        let outcome = read_outcome(answer);
        if let LoginOutcome::Refused(reason) = &outcome {
            return Ok(Step::Failed(reason.clone()));
        }
        let flow = self.flow.clone();
        let step = self.settle(flow, outcome)?;
        if matches!(step, Step::SignedIn(_)) {
            self.ticket = None;
        }
        Ok(step)
    }

    /// Whether a refused code left the sign-in waiting for another.
    #[must_use]
    pub const fn wants_code(&self) -> bool {
        matches!(self.flow, Flow::Mfa { .. }) && self.ticket.is_some()
    }

    /// Posts the credentials, through a client that belongs to this sign-in and
    /// nobody else.
    ///
    /// The session is anonymous: a sign-in carries no token, and its buckets are
    /// its own, so an attempt in progress never spends a running account's
    /// allowance.
    ///
    /// An instance that asks for a CAPTCHA answers the first post with the
    /// challenge and nothing else. It is solved here and the same request goes
    /// again with the answer, once: a second challenge is shown to the person
    /// rather than solved again.
    ///
    /// The MFA ticket in an answer that asks for a second factor comes back
    /// beside the outcome.
    fn post(
        &self,
        body: &Value,
        transport: &dyn Transport,
    ) -> Result<(LoginOutcome, Option<Secret>), Error> {
        let mut answer = self.send(body, transport, None);
        // Two challenges at most: one whose answer the instance did not take,
        // because it expired or was already spent, is worth one more, and no
        // instance gets a third.
        for _ in 0..2 {
            match answer {
                Err(Error::CaptchaRequired(challenge)) => {
                    let solved = crate::auth::solve_altcha(&challenge, CAPTCHA_BUDGET)?;
                    answer = self.send(body, transport, Some(solved.token.expose()));
                }
                other => return Ok(with_ticket(other)),
            }
        }
        Ok(with_ticket(answer))
    }

    /// One post of the credentials, with a solved CAPTCHA when there is one.
    fn send(
        &self,
        body: &Value,
        transport: &dyn Transport,
        captcha: Option<&str>,
    ) -> Result<Value, Error> {
        self.send_to("POST /v1/auth/login", body, transport, captcha)
    }

    /// One anonymous post to one of the sign-in's operations.
    fn send_to(
        &self,
        name: &str,
        body: &Value,
        transport: &dyn Transport,
        captcha: Option<&str>,
    ) -> Result<Value, Error> {
        let session = Headers {
            token: Secret::new(String::new()),
            language: "en".to_owned(),
            user_agent: user_agent(),
        };
        let mut limiter = Limiter::new(std::time::Duration::from_secs(30));
        let operation = crate::api::catalog::find(name)
            .ok_or_else(|| Error::unsupported(format!("this build has no {name}")))?;
        let mut client = Client {
            session: &session,
            limiter: &mut limiter,
            transport,
            endpoints: &self.discovered.endpoints,
            bounds: Bounds::default(),
        };
        match captcha {
            Some(token) => {
                client.call_with_header(operation, &[], &[], Some(body), ("X-Captcha-Token", token))
            }
            None => client.call_with(operation, &[], &[], Some(body)),
        }
    }

    /// Moves the flow on with what the instance answered.
    fn settle(&mut self, flow: Flow, outcome: LoginOutcome) -> Result<Step, Error> {
        // `answered` needs the flow the request was made from, which `spend`
        // kept; the state machine refuses anything it did not ask for.
        let next = match flow.answered(outcome) {
            Ok(next) => next,
            Err(error) => {
                // A challenge the first answer could not clear, or one this
                // derivation does not solve, is the instance's own to answer:
                // saying so is what a person can act on.
                let reason = match error {
                    Error::CaptchaRequired(_) => {
                        "the instance wants a CAPTCHA Yapfast could not solve".to_owned()
                    }
                    other => other.to_string(),
                };
                self.flow = self.flow.failed(reason.clone());
                return Ok(Step::Failed(reason));
            }
        };
        self.flow = next;
        Ok(self.step())
    }

    /// Reads the account's own user and name, which a finished sign-in needs
    /// before the account can be listed.
    pub fn name_itself(
        &mut self,
        transport: &dyn Transport,
        signed_in: &mut SignedIn,
    ) -> Result<(), Error> {
        let session = Headers {
            token: signed_in.session.token.clone(),
            language: "en".to_owned(),
            user_agent: user_agent(),
        };
        let mut limiter = Limiter::new(std::time::Duration::from_secs(30));
        let operation = crate::api::catalog::find("GET /v1/users/@me")
            .ok_or_else(|| Error::unsupported("this build has no GET /v1/users/@me"))?;
        let body = Client {
            session: &session,
            limiter: &mut limiter,
            transport,
            endpoints: &self.discovered.endpoints,
            bounds: Bounds::default(),
        }
        .call(operation, &[])?;
        let me = crate::model::read::<crate::model::User>("user", &body)?;
        me.id.as_str().clone_into(&mut signed_in.user);
        me.display_name().clone_into(&mut signed_in.name);
        Ok(())
    }

    /// The key an account signed in to this instance is stored under.
    ///
    /// A user id this build cannot read is the one thing that stops a good
    /// session being kept, so the id itself comes back with the refusal: an
    /// instance that names its users some other way says which name.
    pub fn key(&self, account: FluxerAccountId, user: &str) -> Result<FluxerAccountKey, Error> {
        Ok(FluxerAccountKey::new(
            account,
            self.origin.key(),
            FluxerUserId::parse(user).map_err(|_| {
                Error::validation(format!(
                    "the instance named this account {user:?}, which is not a user id"
                ))
            })?,
        ))
    }
}

/// How long one instance's CAPTCHA may be solved for. An instance sizes its own
/// challenge so that a browser's workers finish well inside this; a key prefix
/// nobody reaches ends as a refusal rather than a spinning core.
const CAPTCHA_BUDGET: std::time::Duration = std::time::Duration::from_secs(20);

/// What Yapfast calls itself to an instance.
fn user_agent() -> String {
    format!("Yapfast/{}", env!("CARGO_PKG_VERSION"))
}

/// Reads a sign-in answer, with the MFA ticket when it carries one.
fn with_ticket(answer: Result<Value, Error>) -> (LoginOutcome, Option<Secret>) {
    let ticket = answer
        .as_ref()
        .ok()
        .and_then(|body| body.get("ticket"))
        .and_then(Value::as_str)
        .map(|ticket| Secret::new(ticket.to_owned()));
    (read_outcome(answer), ticket)
}

/// Reads a sign-in answer as what the instance meant.
///
/// A successful sign-in names a token, at the top level or under `token`; a
/// second factor comes back as a challenge, and a CAPTCHA as a challenge that
/// has to be solved before the request is repeated.
fn read_outcome(answer: Result<Value, Error>) -> LoginOutcome {
    let body = match answer {
        Ok(body) => body,
        // A CAPTCHA is a step the flow cannot take by itself, and it carries
        // what has to be solved.
        Err(Error::CaptchaRequired(challenge)) => return LoginOutcome::Captcha(challenge),
        // A refusal is not an outcome the flow can move on from: the caller
        // shows what the instance said, which is the one thing a person can act
        // on.
        Err(error) => return LoginOutcome::Refused(error.to_string()),
    };
    if let Some(token) = body
        .get("token")
        .or_else(|| body.get("session_token"))
        .and_then(Value::as_str)
    {
        return LoginOutcome::SignedIn(Session::new(token));
    }
    if body.get("mfa").and_then(Value::as_bool) == Some(true) {
        let expiry_ms = body
            .get("expiry_ms")
            .and_then(Value::as_u64)
            .unwrap_or_default();
        return LoginOutcome::Mfa(MfaChallenge::Totp { expiry_ms });
    }
    if let Some(challenge) = body
        .get("altcha_challenge")
        .or_else(|| body.get("captcha"))
        .or_else(|| body.get("altcha"))
    {
        return LoginOutcome::Captcha(Box::new(challenge.clone()));
    }
    if body.get("unverified").and_then(Value::as_bool) == Some(true) {
        return LoginOutcome::Unverified;
    }
    LoginOutcome::Refused("the instance's answer named no session".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::{Limits, RawEndpoints};

    /// An instance that asks for a CAPTCHA on the first post and takes the
    /// second, which is what chat.desu.re does.
    struct Chaltenged {
        challenge: Value,
        posts: std::sync::Mutex<Vec<Option<String>>>,
    }

    impl Transport for Chaltenged {
        fn execute(
            &self,
            request: &crate::http::Request,
            _bounds: &Bounds,
        ) -> Result<crate::http::Response, Error> {
            assert!(request.url.ends_with("/auth/login"), "{}", request.url);
            let token = request
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("X-Captcha-Token"))
                .map(|(_, value)| value.clone());
            self.posts.lock().expect("posts").push(token.clone());
            match token {
                None => Ok(crate::http::Response {
                    status: 400,
                    headers: Vec::new(),
                    body: serde_json::json!({
                        "code": "CAPTCHA_REQUIRED",
                        "message": "Verification required. Try again.",
                        "altcha_challenge": self.challenge,
                    })
                    .to_string()
                    .into_bytes(),
                }),
                Some(_) => Ok(crate::http::Response {
                    status: 200,
                    headers: Vec::new(),
                    body: br#"{"token":"token-ann"}"#.to_vec(),
                }),
            }
        }
    }

    /// A challenge whose key, after `counter`, starts with the prefix the
    /// instance published, built the way an instance builds one.
    fn challenge() -> Value {
        let nonce = "00112233445566778899aabbccddeeff";
        let salt = "fedcba98765432100123456789abcdef";
        let mut password = crate::auth::tests::unhex(nonce).expect("hex");
        password.extend_from_slice(&7u32.to_be_bytes());
        let digest = crate::auth::tests::pbkdf2(&password, salt, 1);
        serde_json::json!({
            "parameters": {
                "algorithm": "PBKDF2/SHA-256",
                "nonce": nonce,
                "salt": salt,
                "cost": 1,
                "keyLength": 32,
                "keyPrefix": digest,
            },
            "signature": "sig",
        })
    }

    fn instance() -> Discovered {
        let origin = Origin::parse("https://fluxer.com", AddressPolicy::default()).expect("origin");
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
            endpoints: endpoints.validate(&origin).expect("endpoints"),
            features: crate::instance::Features {
                captcha: crate::instance::Captcha::Altcha,
                ..crate::instance::Features::default()
            },
            limits: Limits::default(),
        }
    }

    #[test]
    fn a_challenge_is_solved_and_the_same_post_answers_it() {
        let discovered = instance();
        let origin = discovered.origin.clone();
        let mut sign_in = SignIn {
            flow: Flow::start(discovered.clone()),
            origin,
            discovered,
            ticket: None,
        };
        let transport = Chaltenged {
            challenge: challenge(),
            posts: std::sync::Mutex::new(Vec::new()),
        };
        let step = sign_in
            .spend(
                Secret::new("hunter2".to_owned()),
                "ann",
                None,
                None,
                &transport,
            )
            .expect("a step");
        assert!(
            matches!(step, Step::SignedIn(_)),
            "the challenge was answered rather than shown: {step:?}"
        );
        // Two posts: the one that asked, and the one carrying the answer.
        assert_eq!(transport.posts.lock().expect("posts").len(), 2);
    }

    /// An instance that asks for a second factor, as Fluxer's does: the
    /// password answers with a ticket, and the code is sent with it.
    struct TwoFactor {
        posts: std::sync::Mutex<Vec<(String, Value)>>,
    }

    impl Transport for TwoFactor {
        fn execute(
            &self,
            request: &crate::http::Request,
            _bounds: &Bounds,
        ) -> Result<crate::http::Response, Error> {
            let body: Value =
                serde_json::from_slice(request.body.as_deref().unwrap_or_default()).expect("json");
            self.posts
                .lock()
                .expect("posts")
                .push((request.url.clone(), body.clone()));
            let (status, answer) = if request.url.ends_with("/auth/login") {
                (
                    200,
                    serde_json::json!({"mfa": true, "ticket": "t-1", "totp": true}),
                )
            } else if body["ticket"] != "t-1" || body["code"] != "123456" {
                (
                    400,
                    serde_json::json!({"code": "INVALID_FORM_BODY", "message": "invalid code"}),
                )
            } else {
                (
                    200,
                    serde_json::json!({"token": "token-ann", "user_id": "10"}),
                )
            };
            Ok(crate::http::Response {
                status,
                headers: Vec::new(),
                body: answer.to_string().into_bytes(),
            })
        }
    }

    #[test]
    fn a_code_goes_with_the_ticket_and_a_wrong_one_can_be_typed_again() {
        let discovered = Discovered {
            features: crate::instance::Features::default(),
            ..instance()
        };
        let origin = discovered.origin.clone();
        let mut sign_in = SignIn {
            flow: Flow::start(discovered.clone()),
            origin,
            discovered,
            ticket: None,
        };
        let transport = TwoFactor {
            posts: std::sync::Mutex::new(Vec::new()),
        };
        let step = sign_in
            .spend(
                Secret::new("hunter2".to_owned()),
                "ann",
                None,
                None,
                &transport,
            )
            .expect("a step");
        assert!(matches!(step, Step::Mfa(_)), "{step:?}");
        assert!(sign_in.wants_code());

        let step = sign_in
            .spend_code(Secret::new("000000".to_owned()), &transport)
            .expect("a step");
        assert!(
            matches!(&step, Step::Failed(why) if why == "That code didn't work. Try again."),
            "{step:?}"
        );
        assert!(sign_in.wants_code(), "a wrong code leaves the step open");

        let step = sign_in
            .spend_code(Secret::new(" 123456 ".to_owned()), &transport)
            .expect("a step");
        assert!(matches!(step, Step::SignedIn(_)), "{step:?}");
        assert!(!sign_in.wants_code());
        let posts = transport.posts.lock().expect("posts");
        assert!(
            posts[1].0.ends_with("/auth/login/mfa/totp"),
            "{}",
            posts[1].0
        );
        assert_eq!(posts[2].1["ticket"], "t-1");
        assert!(posts[2].1.get("password").is_none());
    }

    #[test]
    fn an_answer_with_no_session_is_a_refusal_not_a_second_factor() {
        assert!(matches!(
            read_outcome(Ok(serde_json::json!({}))),
            LoginOutcome::Refused(_)
        ));
        assert!(matches!(
            read_outcome(Ok(serde_json::json!({"mfa": false}))),
            LoginOutcome::Refused(_)
        ));
    }
}
