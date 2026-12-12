//! Fluxer in the window: the sign-in form, and what the window asks of the
//! core for Fluxer's accounts.
//!
//! A Fluxer account works the way a Matrix account does. It signs in on the
//! sign-in screen, or under Manage Accounts, with an instance, a login and a
//! password. Its guilds and direct messages are the rail's servers and rooms,
//! and the timeline, composer and member list are the shared ones. Everything
//! else is the core's: this module only keeps what is typed into the form.

use iced::{
    Alignment, Element, Length,
    widget::{Space, column, row, text},
};
use yapfast_core::fluxer::AccountId;
use yapfast_core::fluxer_chat::{CaptchaKind, FluxerEvent};

use crate::{
    app::Message,
    controls::{self, Kind, field},
    ctx::Ctx,
    form,
    signin::forget,
};

/// The form's fields, for focus and the tests.
pub const INSTANCE: &str = "fluxer-instance";
pub const LOGIN: &str = "fluxer-login";
pub const PASSWORD: &str = "fluxer-password";
pub const CODE: &str = "fluxer-code";

/// What is done on the sign-in form and to an account.
#[derive(Clone, PartialEq, Eq)]
pub enum Event {
    Instance(String),
    Login(String),
    Password(String),
    AllowLocal(bool),
    SignIn,
    /// A two-factor code, typed.
    Code(String),
    /// Leave the code step for the form.
    Cancel,
    /// Show this account's guilds in the rail.
    Show(AccountId),
    SignOut(AccountId),
}

impl std::fmt::Debug for Event {
    /// The password shows as its kind only.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Instance(text) => write!(formatter, "Instance({text:?})"),
            Self::Login(text) => write!(formatter, "Login({text:?})"),
            Self::Password(_) => formatter.write_str("Password(..)"),
            Self::AllowLocal(on) => write!(formatter, "AllowLocal({on})"),
            Self::SignIn => formatter.write_str("SignIn"),
            Self::Code(_) => formatter.write_str("Code(..)"),
            Self::Cancel => formatter.write_str("Cancel"),
            Self::Show(account) => write!(formatter, "Show({account})"),
            Self::SignOut(account) => write!(formatter, "SignOut({account})"),
        }
    }
}

/// The sign-in form, and what the window has yet to ask the core.
pub struct Fluxer {
    /// The instance's address, Fluxer's own until changed.
    pub instance: String,
    /// An email address or a user name, as the instance takes.
    pub login: String,
    /// Kept only until the instance has answered discovery, then sent and
    /// forgotten.
    pub password: String,
    /// Reach an instance on a private address, or over plain http.
    pub allow_local: bool,
    /// A sign-in is under way.
    pub busy: bool,
    /// Why the last sign-in didn't finish.
    pub error: Option<String>,
    /// The account a sign-in settles on, once its instance has answered.
    account: Option<AccountId>,
    /// The two-factor code typed, while the instance asks for one.
    pub code: Option<String>,
    queued: Vec<Request>,
}

impl Default for Fluxer {
    fn default() -> Self {
        Self {
            instance: yapfast_fluxer::instance::OFFICIAL_ORIGIN.to_owned(),
            login: String::new(),
            password: String::new(),
            allow_local: false,
            busy: false,
            error: None,
            account: None,
            code: None,
            queued: Vec::new(),
        }
    }
}

impl std::fmt::Debug for Fluxer {
    /// Without the password.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Fluxer")
            .field("instance", &self.instance)
            .field("login", &self.login)
            .field("allow_local", &self.allow_local)
            .field("busy", &self.busy)
            .field("error", &self.error)
            .field("asks_code", &self.code.is_some())
            .finish_non_exhaustive()
    }
}

/// What the window asks the core for.
#[derive(Clone, PartialEq, Eq)]
pub enum Request {
    /// Read the instance's discovery document.
    Discover {
        origin: String,
        allow_local: bool,
    },
    /// Spend the password on the instance discovery found.
    SignIn {
        origin: String,
        account: AccountId,
        identity: String,
        password: String,
    },
    /// Send a two-factor code for the sign-in waiting for one.
    Code {
        account: AccountId,
        code: String,
    },
    /// List this account's guilds in the rail.
    Rooms(AccountId),
    SignOut(AccountId),
}

impl std::fmt::Debug for Request {
    /// Without the password.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Discover {
                origin,
                allow_local,
            } => write!(formatter, "Discover({origin:?}, {allow_local})"),
            Self::SignIn {
                origin, identity, ..
            } => write!(formatter, "SignIn({origin:?}, {identity:?}, ..)"),
            Self::Code { account, .. } => write!(formatter, "Code({account}, ..)"),
            Self::Rooms(account) => write!(formatter, "Rooms({account})"),
            Self::SignOut(account) => write!(formatter, "SignOut({account})"),
        }
    }
}

impl Fluxer {
    pub fn update(&mut self, event: Event) {
        match event {
            Event::Instance(text) => self.instance = text,
            Event::Login(text) => self.login = text,
            Event::Password(text) => self.password = text,
            Event::AllowLocal(on) => self.allow_local = on,
            Event::SignIn if self.code.is_some() => self.send_code(),
            Event::SignIn => self.sign_in(),
            Event::Code(text) => {
                if let Some(code) = &mut self.code {
                    *code = text;
                }
            }
            Event::Cancel => {
                if let Some(code) = &mut self.code {
                    forget(code);
                }
                self.code = None;
                self.busy = false;
                self.error = None;
            }
            Event::Show(account) => self.queued.push(Request::Rooms(account)),
            Event::SignOut(account) => self.queued.push(Request::SignOut(account)),
        }
    }

    /// Asks the instance about itself; the password follows once it answers.
    fn sign_in(&mut self) {
        if self.busy {
            return;
        }
        let missing = if self.instance.trim().is_empty() {
            Some("Enter the instance's address, such as https://fluxer.com.")
        } else if self.login.trim().is_empty() {
            Some("Enter your email or username.")
        } else if self.password.is_empty() {
            Some("Enter your password.")
        } else {
            None
        };
        if let Some(missing) = missing {
            self.error = Some(missing.to_owned());
            return;
        }
        self.busy = true;
        self.error = None;
        self.queued.push(Request::Discover {
            origin: self.instance.trim().to_owned(),
            allow_local: self.allow_local,
        });
    }

    /// Sends the two-factor code typed.
    fn send_code(&mut self) {
        let (Some(code), Some(account)) = (&mut self.code, self.account) else {
            return;
        };
        if self.busy {
            return;
        }
        if code.trim().is_empty() {
            self.error = Some("Enter the code from your authenticator app.".to_owned());
            return;
        }
        self.busy = true;
        self.error = None;
        self.queued.push(Request::Code {
            account,
            code: std::mem::take(code),
        });
    }

    /// Takes in what a Fluxer account or sign-in said.
    pub fn apply(&mut self, event: &FluxerEvent) {
        match event {
            FluxerEvent::Discovered {
                origin,
                account,
                captcha,
                ..
            } if self.busy => {
                if *captcha == CaptchaKind::Unsupported {
                    self.fail("This instance asks for a check Yapfast can't answer.");
                    return;
                }
                self.account = Some(*account);
                self.queued.push(Request::SignIn {
                    origin: origin.clone(),
                    account: *account,
                    identity: self.login.trim().to_owned(),
                    password: std::mem::take(&mut self.password),
                });
            }
            FluxerEvent::NeedsMfa { kind, .. } if self.busy => {
                if *kind == yapfast_core::fluxer_chat::MfaKind::SecurityKey {
                    self.fail(
                        "This account signs in with a security key, which Yapfast can't use yet.",
                    );
                    return;
                }
                self.busy = false;
                self.error = None;
                forget(&mut self.password);
                self.code = Some(String::new());
            }
            // A refused code leaves the step open for another.
            FluxerEvent::Refused { reason, .. } if self.busy && self.code.is_some() => {
                self.busy = false;
                self.error = Some(sentence(reason));
            }
            FluxerEvent::Refused { reason, .. }
            | FluxerEvent::Failed {
                account: None,
                reason,
            } if self.busy => self.fail(reason),
            FluxerEvent::SignedIn { account, .. } => {
                self.busy = false;
                self.error = None;
                self.login.clear();
                forget(&mut self.password);
                self.code = None;
                self.account = None;
                // The new account's guilds take the rail.
                self.queued.push(Request::Rooms(*account));
            }
            _ => {}
        }
    }

    /// Ends the sign-in with why, keeping what was typed but the password.
    fn fail(&mut self, reason: &str) {
        self.busy = false;
        forget(&mut self.password);
        self.error = Some(sentence(reason));
    }

    /// What the window has yet to ask the core, oldest first.
    pub fn requests(&mut self) -> impl Iterator<Item = Request> + '_ {
        self.queued.drain(..)
    }
}

/// A reason as the form shows it: capitalised, and ending in a full stop.
fn sentence(reason: &str) -> String {
    let reason = reason.trim();
    let mut chars = reason.chars();
    let mut words: String = chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default();
    if !words.ends_with(['.', '!', '?']) {
        words.push('.');
    }
    words
}

/// The core action a request becomes.
#[must_use]
pub fn action(request: Request) -> yapfast_core::application::Action {
    use yapfast_core::application::FluxerAction;
    yapfast_core::application::Action::Fluxer(Box::new(match request {
        Request::Discover {
            origin,
            allow_local,
        } => FluxerAction::Discover {
            origin,
            allow_local,
        },
        Request::SignIn {
            origin,
            account,
            identity,
            password,
        } => FluxerAction::SignIn {
            origin,
            account,
            identity,
            password: yapfast_fluxer::error::Secret::new(password),
        },
        Request::Code { account, code } => FluxerAction::Code {
            account,
            code: yapfast_fluxer::error::Secret::new(code),
        },
        Request::Rooms(account) => FluxerAction::Rooms(account),
        Request::SignOut(account) => FluxerAction::SignOut(account),
    }))
}

/// Whether an address may be one on this computer's network, for which the
/// form offers to allow that.
fn looks_local(address: &str) -> bool {
    let address = address.trim();
    if address.starts_with("http://") {
        return true;
    }
    let host = address
        .trim_start_matches("https://")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    let host = host
        .rsplit_once(':')
        .filter(|(_, port)| port.chars().all(|c| c.is_ascii_digit()))
        .map_or(host, |(host, _)| host);
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host == "localhost"
        || host.parse::<std::net::IpAddr>().is_ok()
        || [".local", ".lan", ".home.arpa", ".internal", ".localhost"]
            .iter()
            .any(|suffix| host.ends_with(suffix))
}

/// The sign-in form: instance, login and password, as Matrix's has them.
/// The sign-in screen and Manage Accounts each put it under their own
/// heading.
pub fn form<'a>(cx: Ctx<'a>) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let fluxer = cx.fluxer;
    let open = !fluxer.busy;
    let said = Message::Fluxer;
    if let Some(code) = &fluxer.code {
        return code_step(cx, code);
    }
    let input = |id, placeholder, value, secure| field(theme, id, placeholder, value, secure, open);
    let mut instance = input(INSTANCE, "https://fluxer.com", &fluxer.instance, false);
    let mut login = input(LOGIN, "you@example.com", &fluxer.login, false);
    let mut password = input(PASSWORD, "", &fluxer.password, true);
    if open {
        instance = instance.on_input(move |text| said(Event::Instance(text)));
        login = login.on_input(move |text| said(Event::Login(text)));
        password = password
            .on_input(move |text| said(Event::Password(text)))
            .on_submit(said(Event::SignIn));
    }
    let mut parts = column![
        crate::signin::label(theme, "INSTANCE"),
        instance,
        Space::new().height(4),
        crate::signin::label(theme, "EMAIL OR USERNAME"),
        login,
        Space::new().height(4),
        crate::signin::label(theme, "PASSWORD"),
        password,
    ]
    .spacing(8)
    .width(Length::Fill);
    // A server on this computer's network is refused unless allowed: the
    // choice shows for an address that looks like one, or once a sign-in has
    // failed, as one whose name resolves to a private address does.
    if fluxer.allow_local || looks_local(&fluxer.instance) || fluxer.error.is_some() {
        parts = parts.push(Space::new().height(4)).push(
            row![
                form::toggle(
                    theme,
                    fluxer.allow_local,
                    open.then(|| said(Event::AllowLocal(!fluxer.allow_local))),
                ),
                text("This server is on my own network. Allow plain http and private addresses.")
                    .size(14)
                    .color(theme.secondary)
                    .width(Length::Fill),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }
    parts = parts.push(Space::new().height(12)).push(
        controls::action(
            theme,
            if fluxer.busy {
                "Signing in..."
            } else {
                "Sign in"
            },
            Kind::Primary,
            open.then_some(said(Event::SignIn)),
        )
        .wide(44.0),
    );
    if let Some(error) = &fluxer.error {
        parts = parts.push(
            text(error.clone())
                .size(15)
                .color(theme.danger)
                .width(Length::Fill),
        );
    }
    parts.into()
}

/// The code step: the instance asked for a second factor.
fn code_step<'a>(cx: Ctx<'a>, code: &str) -> Element<'a, Message> {
    let theme = cx.look.theme;
    let fluxer = cx.fluxer;
    let open = !fluxer.busy;
    let mut entry = field(theme, CODE, "123456", code, false, open);
    if open {
        entry = entry
            .on_input(|text| Message::Fluxer(Event::Code(text)))
            .on_submit(Message::Fluxer(Event::SignIn));
    }
    let mut parts = column![
        crate::signin::label(theme, "TWO-FACTOR CODE"),
        entry,
        text("Enter the code from your authenticator app, or a backup code.")
            .size(14)
            .color(theme.secondary)
            .width(Length::Fill),
        Space::new().height(12),
        controls::action(
            theme,
            if fluxer.busy { "Checking..." } else { "Verify" },
            Kind::Primary,
            open.then_some(Message::Fluxer(Event::SignIn)),
        )
        .wide(44.0),
        controls::action(
            theme,
            "Start over",
            Kind::Plain,
            open.then_some(Message::Fluxer(Event::Cancel)),
        )
        .wide(36.0),
    ]
    .spacing(8)
    .width(Length::Fill);
    if let Some(error) = &fluxer.error {
        parts = parts.push(
            text(error.clone())
                .size(15)
                .color(theme.danger)
                .width(Length::Fill),
        );
    }
    parts.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use yapfast_core::fluxer_chat::{Identity, Registration};

    fn filled() -> Fluxer {
        let mut fluxer = Fluxer::default();
        fluxer.update(Event::Login("me@example.com".into()));
        fluxer.update(Event::Password("hunter2".into()));
        fluxer
    }

    fn discovered(account: AccountId, captcha: CaptchaKind) -> FluxerEvent {
        FluxerEvent::Discovered {
            origin: "https://fluxer.com".into(),
            name: "Fluxer".into(),
            account,
            identity: Identity::Either,
            registration: Registration::Open,
            captcha,
        }
    }

    #[test]
    fn one_press_discovers_then_spends_the_password_once() {
        let mut fluxer = filled();
        fluxer.update(Event::SignIn);
        assert!(fluxer.busy);
        let asked: Vec<_> = fluxer.requests().collect();
        assert_eq!(
            asked,
            [Request::Discover {
                origin: "https://fluxer.com".into(),
                allow_local: false,
            }]
        );
        // A second press while it's under way asks nothing.
        fluxer.update(Event::SignIn);
        assert_eq!(fluxer.requests().count(), 0);

        let account = AccountId::of("https://fluxer.com");
        fluxer.apply(&discovered(account, CaptchaKind::Altcha));
        let asked: Vec<_> = fluxer.requests().collect();
        assert_eq!(
            asked,
            [Request::SignIn {
                origin: "https://fluxer.com".into(),
                account,
                identity: "me@example.com".into(),
                password: "hunter2".into(),
            }]
        );
        assert!(fluxer.password.is_empty(), "sent, and no longer kept");

        fluxer.apply(&FluxerEvent::SignedIn {
            account,
            origin: "https://fluxer.com".into(),
            name: "me".into(),
            user: "10".into(),
        });
        assert!(!fluxer.busy);
        assert!(fluxer.login.is_empty());
        assert_eq!(
            fluxer.requests().collect::<Vec<_>>(),
            [Request::Rooms(account)]
        );
    }

    #[test]
    fn a_refusal_says_why_and_keeps_the_login() {
        let mut fluxer = filled();
        fluxer.update(Event::SignIn);
        fluxer.apply(&FluxerEvent::Refused {
            origin: None,
            reason: "the password is wrong".into(),
        });
        assert!(!fluxer.busy);
        assert_eq!(fluxer.error.as_deref(), Some("The password is wrong."));
        assert_eq!(fluxer.login, "me@example.com");
        assert!(fluxer.password.is_empty());
    }

    #[test]
    fn an_empty_field_is_named_before_anything_is_asked() {
        let mut fluxer = Fluxer::default();
        fluxer.update(Event::SignIn);
        assert!(!fluxer.busy);
        assert_eq!(
            fluxer.error.as_deref(),
            Some("Enter your email or username.")
        );
        assert_eq!(fluxer.requests().count(), 0);
    }

    #[test]
    fn an_unanswerable_check_or_a_second_factor_stops_the_sign_in() {
        let account = AccountId::of("https://fluxer.com");
        let mut fluxer = filled();
        fluxer.update(Event::SignIn);
        let _ = fluxer.requests().count();
        fluxer.apply(&discovered(account, CaptchaKind::Unsupported));
        assert!(!fluxer.busy);
        assert!(fluxer.password.is_empty());
        assert_eq!(fluxer.requests().count(), 0);

        let mut fluxer = filled();
        fluxer.update(Event::SignIn);
        fluxer.apply(&FluxerEvent::NeedsMfa {
            origin: "https://fluxer.com".into(),
            kind: yapfast_core::fluxer_chat::MfaKind::SecurityKey,
        });
        assert!(!fluxer.busy);
        assert!(fluxer.error.as_deref().unwrap().contains("security key"));
    }

    #[test]
    fn a_code_is_asked_for_sent_once_and_asked_again_when_refused() {
        let account = AccountId::of("https://fluxer.com");
        let mut fluxer = filled();
        fluxer.update(Event::SignIn);
        fluxer.apply(&discovered(account, CaptchaKind::None));
        let _ = fluxer.requests().count();
        fluxer.apply(&FluxerEvent::NeedsMfa {
            origin: "https://fluxer.com".into(),
            kind: yapfast_core::fluxer_chat::MfaKind::Code,
        });
        assert!(!fluxer.busy);
        assert_eq!(fluxer.code.as_deref(), Some(""));

        fluxer.update(Event::Code("123456".into()));
        fluxer.update(Event::SignIn);
        assert!(fluxer.busy);
        assert_eq!(
            fluxer.requests().collect::<Vec<_>>(),
            [Request::Code {
                account,
                code: "123456".into(),
            }]
        );
        assert_eq!(fluxer.code.as_deref(), Some(""), "sent, and no longer kept");

        fluxer.apply(&FluxerEvent::Refused {
            origin: None,
            reason: "invalid code".into(),
        });
        assert!(!fluxer.busy);
        assert_eq!(fluxer.code.as_deref(), Some(""));
        assert_eq!(fluxer.error.as_deref(), Some("Invalid code."));

        fluxer.apply(&FluxerEvent::SignedIn {
            account,
            origin: "https://fluxer.com".into(),
            name: "me".into(),
            user: "10".into(),
        });
        assert!(fluxer.code.is_none());
    }

    #[test]
    fn a_discovery_nobody_asked_for_sends_nothing() {
        let mut fluxer = filled();
        fluxer.apply(&discovered(
            AccountId::of("https://fluxer.com"),
            CaptchaKind::None,
        ));
        assert_eq!(fluxer.requests().count(), 0);
        assert_eq!(fluxer.password, "hunter2");
    }

    #[test]
    fn local_addresses_are_told_apart() {
        for local in [
            "http://chat.example.com",
            "https://localhost:8080",
            "https://192.168.1.4",
            "https://[::1]:443/",
            "https://box.lan",
            "https://nas.home.arpa/fluxer",
        ] {
            assert!(looks_local(local), "{local}");
        }
        for public in ["https://fluxer.com", "https://chat.example.com:8443/x"] {
            assert!(!looks_local(public), "{public}");
        }
    }

    #[test]
    fn debug_leaves_the_password_out() {
        let fluxer = filled();
        assert!(!format!("{fluxer:?}").contains("hunter2"));
        assert!(!format!("{:?}", Event::Password("hunter2".into())).contains("hunter2"));
        let request = Request::SignIn {
            origin: "o".into(),
            account: AccountId::of("o"),
            identity: "me".into(),
            password: "hunter2".into(),
        };
        assert!(!format!("{request:?}").contains("hunter2"));
    }
}
