// The section's model is wider than the one view that draws it: the sign-in's
// steps, the statuses and the row helpers are what the tests exercise, and
// each is what the next view will read. An allow naming the tests keeps that
// readable, where a blanket one would hide a genuinely unused item beside them.
#![expect(
    dead_code,
    reason = "the sign-in's model is exercised by this module's tests and read by the views"
)]

//! The Fluxer section of Settings, and the sign-in that fills it.
//!
//! This is the window's state and nothing else: what the section shows, what the
//! person may type, and which step of a sign-in they are on. Discovery and the
//! sign-in request are core's, so that a failure shows here before a password is
//! asked for, which is the whole point of discovering first.

use std::fmt;

/// One Fluxer account in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountRow {
    /// Which account it is, as the core names it.
    pub account: yapfast_core::fluxer::AccountId,
    /// The instance it is on, as it is shown.
    pub origin: String,
    /// The user name there.
    pub username: String,
    /// What it is doing.
    pub status: RowStatus,
}

/// What an account is doing, in the words the row uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowStatus {
    /// Connected.
    Connected,
    /// Reconnecting, with the instance's own reason.
    Waiting(String),
    /// Stopped, with the reason to show.
    Stopped(String),
    /// Signing in.
    SigningIn,
}

impl RowStatus {
    /// What the row says.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Connected => "connected".to_owned(),
            Self::Waiting(reason) => format!("reconnecting: {reason}"),
            Self::Stopped(reason) => format!("stopped: {reason}"),
            Self::SigningIn => "signing in".to_owned(),
        }
    }

    /// Whether the row offers to sign in again.
    #[must_use]
    pub const fn offers_sign_in(&self) -> bool {
        matches!(self, Self::Stopped(_))
    }
}

/// The Settings section.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    /// The guild the section is showing, whose threads are below.
    pub guild: Option<String>,
    /// That guild's active threads.
    pub threads: Vec<yapfast_core::fluxer_chat::Thread>,
    /// The accounts, in the order they were added.
    pub accounts: Vec<AccountRow>,
    /// What the person has typed into the origin field.
    pub origin: String,
    /// Whether the local-instance warning is showing, and the choice it needs.
    pub allow_local: bool,
    /// The error the last attempt left, shown above the list.
    pub error: Option<String>,
    /// The account whose rooms and searches the section is showing, by its own
    /// id. None shows the first account, which is what a fresh list does.
    pub selected: Option<yapfast_core::fluxer::AccountId>,
    /// Which sign-in is open, if one is.
    pub sign_in: Option<SignIn>,
    /// What the last step asked the core for, which the window takes once.
    request: Option<crate::fluxer::Request>,
}

impl Section {
    /// A section with no accounts, which is what a fresh profile shows.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the section says Fluxer has not been set up yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty()
    }

    /// Fills the origin field with the official instance, which is a shortcut
    /// and nothing more: it discovers itself as any other instance does.
    pub fn use_official_instance(&mut self) {
        "https://fluxer.com".clone_into(&mut self.origin);
        self.error = None;
    }

    /// What the person typed into the open step's field.
    pub fn typed(&mut self, text: String) {
        if let Some(sign_in) = &mut self.sign_in {
            sign_in.text = text;
        }
    }

    /// What the person typed into the password beside it, which only the
    /// credentials step has.
    pub fn typed_password(&mut self, text: String) {
        if let Some(sign_in) = &mut self.sign_in {
            sign_in.password = text;
        }
    }

    /// The step's button, which says what the core should do next.
    ///
    /// Discovery and the sign-in are core's, so the section only says what it
    /// needs; the window carries it out and reports back with `discovered`,
    /// `discovery_failed` or `signed_in`.
    pub fn step_on(&mut self) {
        let Some(sign_in) = &self.sign_in else {
            return;
        };
        // The previous press is still with the core: a second one would send
        // the same password again, or ask for the same document twice.
        if sign_in.busy {
            return;
        }
        let account = crate::fluxer::account_for(&sign_in.origin);
        self.request = match &sign_in.step {
            Step::Discovering | Step::Failed(_) => Some(crate::fluxer::Request::Discover {
                origin: sign_in.origin.clone(),
                allow_local: sign_in.allow_local,
            }),
            Step::Credentials { .. }
            | Step::Mfa
            | Step::Age
            | Step::Registration
            | Step::Recovery
            | Step::Sudo => Some(crate::fluxer::Request::SignIn {
                origin: sign_in.origin.clone(),
                account,
                identity: sign_in.text.clone(),
                password: sign_in.password.clone(),
            }),
            // The platform's own authenticator answers this one: the window
            // hands it the challenge and sends on what it says.
            Step::WebAuthn { .. } => Some(crate::fluxer::Request::WebAuthn {
                origin: sign_in.origin.clone(),
                account,
            }),
            // A browser is opened by the window, which is the only thing that
            // may hand an address to one.
            Step::Sso { .. } | Step::Captcha | Step::Done(_) => None,
        };
        // Once the core has it, the step waits for the answer rather than
        // sending the same password again on a second press.
        if let Some(sign_in) = &mut self.sign_in {
            sign_in.busy = self.request.is_some();
        }
    }

    /// An account's connection came up.
    pub fn connected(&mut self, account: yapfast_core::fluxer::AccountId) {
        self.set_status(account, RowStatus::Connected);
    }

    /// An account is waiting before it reconnects.
    pub fn waiting(&mut self, account: yapfast_core::fluxer::AccountId, for_ms: u64) {
        self.set_status(account, RowStatus::Waiting(format!("{for_ms} ms")));
    }

    /// An account stopped, and why.
    pub fn stopped(&mut self, account: yapfast_core::fluxer::AccountId, reason: &str) {
        self.set_status(account, RowStatus::Stopped(reason.to_owned()));
    }

    /// An account could not do what it was asked, which is shown above the
    /// list rather than replacing it.
    pub fn failed(&mut self, account: Option<yapfast_core::fluxer::AccountId>, reason: &str) {
        match account {
            Some(account) => self.set_status(account, RowStatus::Stopped(reason.to_owned())),
            // A refusal that names no account is the open sign-in's own, so its
            // step says why and offers to try again rather than waiting on.
            None => {
                if let Some(sign_in) = &mut self.sign_in {
                    sign_in.failed(reason);
                }
            }
        }
        self.error = Some(reason.to_owned());
    }

    /// Sets one account's state, by the id the core names it.
    fn set_status(&mut self, account: yapfast_core::fluxer::AccountId, status: RowStatus) {
        if let Some(row) = self.accounts.iter_mut().find(|row| row.account == account) {
            row.status = status;
        }
    }

    /// What the window has to carry out, once.
    pub fn take_request(&mut self) -> Option<crate::fluxer::Request> {
        self.request.take()
    }

    /// Opens the sign-in for the origin in the field.
    ///
    /// An empty origin is refused here rather than after a round trip.
    pub fn begin(&mut self) -> Result<(), String> {
        let origin = self.origin.trim();
        if origin.is_empty() {
            let message =
                "Enter the address of a Fluxer instance, such as https://fluxer.com".to_owned();
            self.error = Some(message.clone());
            return Err(message);
        }
        self.error = None;
        self.sign_in = Some(SignIn {
            origin: origin.to_owned(),
            step: Step::Discovering,
            allow_local: self.allow_local,
            error: None,
            text: String::new(),
            password: String::new(),
            busy: false,
        });
        Ok(())
    }

    /// Shows what discovery said, which decides the form.
    ///
    /// Core reports the instance's own origin rather than the text that was
    /// typed, so the sign-in is pinned to what was actually discovered, and the
    /// three facts the form needs, mapped from the instance's own document.
    pub fn discovered(
        &mut self,
        origin: &str,
        policy: Policy,
        account: yapfast_core::fluxer::AccountId,
    ) {
        let _ = account;
        if self.sign_in.is_none() {
            self.begin().ok();
        }
        if let Some(sign_in) = &mut self.sign_in {
            origin.clone_into(&mut sign_in.origin);
            sign_in.step = Step::Credentials {
                identity: policy.identity,
                registration: policy.registration,
                captcha: policy.captcha,
            };
            sign_in.error = None;
            sign_in.busy = false;
        }
    }

    /// A second factor is needed before the sign-in can go on.
    pub fn needs_mfa(&mut self, kind: yapfast_core::fluxer_chat::MfaKind) {
        if let Some(sign_in) = &mut self.sign_in {
            sign_in.step = match kind {
                yapfast_core::fluxer_chat::MfaKind::Code => Step::Mfa,
                yapfast_core::fluxer_chat::MfaKind::Recovery => Step::Recovery,
                yapfast_core::fluxer_chat::MfaKind::SecurityKey => Step::Sudo,
            };
            // The password has been spent; nothing keeps it past this point.
            sign_in.password.clear();
            sign_in.text.clear();
            sign_in.error = None;
            sign_in.busy = false;
        }
    }

    /// The account the section is showing: the one chosen, or the first.
    ///
    /// Two accounts on one instance are two logins, so everything the section
    /// does that is not about a room -- searching, browsing, a GIF -- belongs to
    /// exactly one of them, and this is which.
    #[must_use]
    pub fn active(&self) -> Option<yapfast_core::fluxer::AccountId> {
        let chosen = self
            .selected
            .filter(|chosen| self.accounts.iter().any(|row| row.account == *chosen));
        chosen.or_else(|| self.accounts.first().map(|row| row.account))
    }

    /// Shows one account's rooms and searches instead of another's.
    ///
    /// The account it replaces keeps its own login and its own rooms in core;
    /// what changes here is which of them the section draws, so switching costs
    /// one request and nothing else.
    pub fn show(&mut self, account: yapfast_core::fluxer::AccountId) {
        if self.accounts.iter().any(|row| row.account == account) {
            self.selected = Some(account);
        }
    }

    /// Whether `account` is the one the section is showing.
    #[must_use]
    pub fn is_shown(&self, account: yapfast_core::fluxer::AccountId) -> bool {
        self.active() == Some(account)
    }

    /// A guild's active threads, as its instance listed them.
    pub fn threads(
        &mut self,
        account: yapfast_core::fluxer::AccountId,
        threads: &[yapfast_core::fluxer_chat::Thread],
    ) {
        let _ = account;
        self.threads = threads.to_vec();
    }

    /// A thread that was just made, which the list shows and the window opens.
    pub fn thread_created(
        &mut self,
        account: yapfast_core::fluxer::AccountId,
        thread: &yapfast_core::fluxer_chat::Thread,
    ) {
        let _ = account;
        if !self.threads.iter().any(|known| known.id == thread.id) {
            self.threads.push(thread.clone());
        }
    }

    /// Shows `guild`'s threads, which the panel that draws them asks for.
    ///
    /// The section shows one guild at a time, which is the bound the room list
    /// already keeps: a second guild replaces the first rather than adding a
    /// second panel.
    pub fn show_guild(&mut self, guild: String) {
        self.guild = Some(guild);
    }

    /// A guild this account joined, which its room list gains.
    pub fn joined(&mut self, account: yapfast_core::fluxer::AccountId, guild: &(String, String)) {
        let row = AccountRow {
            account,
            origin: guild.0.clone(),
            username: guild.1.clone(),
            status: RowStatus::Connected,
        };
        if !self.accounts.iter().any(|known| known.account == account) {
            self.accounts.push(row);
        }
    }

    /// An account finished signing in, so it joins the list.
    ///
    /// Core stored the token and started the account, which is why this only
    /// adds the row.
    pub fn signed_in_as(
        &mut self,
        account: yapfast_core::fluxer::AccountId,
        origin: &str,
        name: &str,
    ) {
        let row = AccountRow {
            account,
            origin: origin.to_owned(),
            username: name.to_owned(),
            status: RowStatus::SigningIn,
        };
        self.sign_in = None;
        self.error = None;
        // The account just added is the one being shown, which is what adding
        // one is for.
        self.selected = Some(account);
        // One row per account: a sign-in repeated replaces its old row rather
        // than making a second one.
        match self
            .accounts
            .iter_mut()
            .find(|existing| existing.account == account)
        {
            Some(existing) => *existing = row,
            None => self.accounts.push(row),
        }
    }

    /// Shows why discovery failed, which is before any password is asked for.
    pub fn discovery_failed(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        if let Some(sign_in) = &mut self.sign_in {
            sign_in.error = Some(reason.clone());
            sign_in.step = Step::Failed(reason.clone());
        }
        self.error = Some(reason);
    }

    /// Closes the sign-in, leaving no account behind.
    pub fn cancel(&mut self) {
        // Nothing was added, so there is nothing to undo: the section goes
        // back to what it was, and no account is left behind.
        self.sign_in = None;
    }

    /// Adds an account, which is what a finished sign-in does.
    pub fn signed_in(&mut self, row: AccountRow) {
        self.sign_in = None;
        self.error = None;
        self.accounts.push(row);
    }

    /// Removes an account from the list.
    ///
    /// The sign-out itself is core's: this only says the row is gone.
    pub fn removed(&mut self, index: usize) -> Option<AccountRow> {
        if self
            .accounts
            .get(index)
            .is_some_and(|row| Some(row.account) == self.selected)
        {
            // The account being shown is going, so the list's first is next.
            self.selected = None;
        }
        if index < self.accounts.len() {
            return Some(self.accounts.remove(index));
        }
        None
    }
}

/// What an instance lets a person do, as discovery reported it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// What a sign-in is typed into.
    pub identity: Identity,
    /// Whether a new account can be made there.
    pub registration: Registration,
    /// Which challenge the instance asks for.
    pub captcha: CaptchaKind,
}

/// What a sign-in is typed into.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Identity {
    /// A user name.
    #[default]
    Username,
    /// An email address.
    Email,
    /// Either, decided by the `@`.
    Either,
}

impl Identity {
    /// The label above the field.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Username => "User name",
            Self::Email => "Email address",
            Self::Either => "User name or email address",
        }
    }

    /// Whether the field is one a password manager should fill.
    #[must_use]
    pub const fn is_email_field(self) -> bool {
        matches!(self, Self::Email)
    }
}

/// Whether a new account can be made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Registration {
    /// Open sign-up.
    #[default]
    Open,
    /// By invitation.
    Invite,
    /// Closed.
    Closed,
}

impl Registration {
    /// Whether the section offers to create an account.
    #[must_use]
    pub const fn offers_sign_up(self) -> bool {
        matches!(self, Self::Open | Self::Invite)
    }
}

/// Which challenge the instance asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CaptchaKind {
    /// None.
    #[default]
    None,
    /// ALTCHA, which Yapfast solves itself.
    Altcha,
    /// One Yapfast cannot answer, so sign-in stops and says so.
    Unsupported,
}

/// A sign-in, step by step.
#[derive(Clone, PartialEq, Eq)]
pub struct SignIn {
    /// The instance being signed in to.
    pub origin: String,
    /// Where it has got to.
    pub step: Step,
    /// Whether the person allowed a local instance.
    pub allow_local: bool,
    /// What went wrong, if anything.
    pub error: Option<String>,
    /// What the person typed into the open step's field.
    pub text: String,
    /// The password, while the credentials step is open. It is cleared the
    /// moment the step changes, so it lives no longer than the request it is
    /// sent with; `Debug` prints its length and never its text.
    pub password: String,
    /// The step's request is with the core, and nothing more can be asked until
    /// it answers. Solving an instance's challenge takes as long as the
    /// instance sizes it for, so the button says so rather than looking dead.
    pub busy: bool,
}

impl fmt::Debug for SignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The credentials step holds a typed password's length and nothing
        // else; this is the shape a log line gets.
        f.debug_struct("SignIn")
            .field("origin", &self.origin)
            .field("step", &self.step)
            .field("allow_local", &self.allow_local)
            .field("error", &self.error)
            .field("password", &self.password.len())
            .field("busy", &self.busy)
            .finish()
    }
}

/// One step of a sign-in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Asking the instance what it offers.
    Discovering,
    /// Typing the name and the password.
    Credentials {
        /// What the field takes.
        identity: Identity,
        /// Whether sign-up is offered beside it.
        registration: Registration,
        /// What the instance asks for on the way.
        captcha: CaptchaKind,
    },
    /// Typing a code from an authenticator app.
    Mfa,
    /// Asking the platform's own authenticator for a security key, which the
    /// window hands to the system as it stands.
    WebAuthn {
        /// The challenge, in the shape the platform's API takes.
        request: yapfast_fluxer::auth::webauthn::Request,
    },

    /// Waiting for the browser to come back with the state it was sent.
    Sso {
        /// Where the browser was sent.
        url: String,
    },
    /// Answering the instance's CAPTCHA.
    Captcha,
    /// A date of birth the instance asks for at sign-up.
    Age,
    /// Creating an account.
    Registration,
    /// Recovering an account, with the instance's own steps.
    Recovery,
    /// A fresh proof, which some actions ask for on top of a session.
    Sudo,
    /// Signed in, with the account's row to add.
    Done(Box<AccountRow>),
    /// Stopped, with the reason to show.
    Failed(String),
}

impl Step {
    /// Whether the person can type into this step.
    #[must_use]
    pub const fn takes_input(&self) -> bool {
        matches!(
            self,
            Self::Credentials { .. }
                | Self::Mfa
                | Self::WebAuthn { .. }
                | Self::Age
                | Self::Registration
                | Self::Recovery
                | Self::Sudo
        )
    }

    /// The button that moves it on, in the words it uses.
    #[must_use]
    pub const fn action(&self) -> &'static str {
        match self {
            Self::Discovering => "Checking the instance…",
            Self::Credentials { .. } => "Sign in",
            Self::Mfa => "Continue",
            Self::WebAuthn { .. } => "Use my security key",
            Self::Sso { .. } => "Open the browser",
            Self::Captcha => "Continue",
            Self::Age => "Continue",
            Self::Registration => "Create account",
            Self::Recovery => "Recover account",
            Self::Sudo => "Continue",
            Self::Done(_) => "Done",
            Self::Failed(_) => "Try again",
        }
    }

    /// What the step is asking for, above its field.
    #[must_use]
    pub fn headline(&self) -> String {
        match self {
            Self::Discovering => "asking the instance what it offers".to_owned(),
            Self::Credentials { identity, .. } => identity.label().to_owned(),
            Self::Mfa => "a code from your authenticator".to_owned(),
            Self::WebAuthn { .. } => "your security key".to_owned(),
            Self::Sso { .. } => "waiting for the browser".to_owned(),
            Self::Captcha => "answering the instance's challenge".to_owned(),
            Self::Age => "your date of birth".to_owned(),
            Self::Registration => "a name for the new account".to_owned(),
            Self::Recovery => "a recovery code".to_owned(),
            Self::Sudo => "your password, once more".to_owned(),
            Self::Done(_) => "signed in".to_owned(),
            Self::Failed(reason) => format!("that did not work: {reason}"),
        }
    }

    /// What the field takes, when the step has one.
    #[must_use]
    pub fn field(&self) -> Option<&'static str> {
        match self {
            Self::Credentials { identity, .. } => Some(identity.label()),
            Self::Mfa => Some("Six-digit code"),
            Self::WebAuthn { .. } => None,
            Self::Age => Some("YYYY-MM-DD"),
            Self::Registration => Some("User name"),
            Self::Recovery => Some("Recovery code"),
            Self::Sudo => Some("Password"),
            _ => None,
        }
    }

    /// What the step says under its field.
    #[must_use]
    pub fn note(&self) -> Option<&'static str> {
        match self {
            Self::Credentials { captcha, .. } => match captcha {
                CaptchaKind::None => None,
                CaptchaKind::Altcha => {
                    Some("Yapfast answers this instance's ALTCHA challenge itself.")
                }
                CaptchaKind::Unsupported => Some(
                    "This instance asks for a challenge Yapfast cannot answer, so it cannot sign in here.",
                ),
            },
            Self::Mfa => Some("The code is only asked for once, and never kept."),
            Self::WebAuthn { .. } => Some(
                "Your system asks for your fingerprint, PIN or security key. Yapfast never sees the key itself.",
            ),
            Self::Sso { .. } => Some("Finish signing in in the browser, then come back here."),
            Self::Captcha => Some("Solving the challenge, which takes a moment."),
            Self::Done(_) => None,
            _ => None,
        }
    }

    /// Whether the step is over, one way or the other.
    #[must_use]
    pub const fn is_finished(&self) -> bool {
        matches!(self, Self::Done(_) | Self::Failed(_))
    }
}

impl SignIn {
    /// Whether this sign-in added an account.
    #[must_use]
    pub const fn added(&self) -> bool {
        matches!(self.step, Step::Done(_))
    }

    /// Whether the CAPTCHA the instance asks for is one Yapfast can answer.
    #[must_use]
    pub fn captcha_is_solvable(&self) -> bool {
        !matches!(
            &self.step,
            Step::Credentials {
                captcha: CaptchaKind::Unsupported,
                ..
            }
        )
    }

    /// Stops it, showing why.
    pub fn failed(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.error = Some(reason.clone());
        self.step = Step::Failed(reason);
        self.busy = false;
    }

    /// Takes the next step, as the flow's own state machine allows.
    pub fn moved_to(&mut self, step: Step) {
        self.step = step;
        self.busy = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The account a sign-in at the test origin settles on.
    fn account() -> yapfast_core::fluxer::AccountId {
        yapfast_core::fluxer::AccountId::of("https://self.hosted")
    }

    fn policy() -> Policy {
        Policy {
            identity: Identity::Either,
            registration: Registration::Invite,
            captcha: CaptchaKind::Altcha,
        }
    }

    #[test]
    fn a_fresh_section_is_empty_and_says_so() {
        let section = Section::new();
        assert!(section.is_empty());
        assert!(section.accounts.is_empty());
        assert!(section.error.is_none());
        assert!(section.sign_in.is_none());
    }

    #[test]
    fn the_official_instance_is_a_shortcut_and_nothing_else() {
        let mut section = Section::new();
        section.use_official_instance();
        assert_eq!(section.origin, "https://fluxer.com");
        assert!(section.begin().is_ok());
        let sign_in = section.sign_in.as_ref().expect("a sign-in");
        assert_eq!(sign_in.origin, "https://fluxer.com");
        assert_eq!(sign_in.step, Step::Discovering);
        assert!(!section.allow_local);
    }

    #[test]
    fn an_empty_origin_is_refused_before_anything_is_asked() {
        let mut section = Section::new();
        section.origin = "   ".to_owned();
        let error = section.begin().expect_err("no instance");
        assert!(error.contains("https://fluxer.com"));
        assert!(section.sign_in.is_none());
        assert_eq!(section.error.as_deref(), Some(error.as_str()));
    }

    #[test]
    fn discovery_says_which_form_to_show_and_failure_happens_first() {
        let mut section = Section::new();
        section.origin = "https://self.hosted".to_owned();
        section.allow_local = true;
        section.begin().unwrap();
        section.discovered("https://self.hosted", policy(), account());
        let sign_in = section.sign_in.as_ref().unwrap();
        assert_eq!(
            sign_in.step,
            Step::Credentials {
                identity: Identity::Either,
                registration: Registration::Invite,
                captcha: CaptchaKind::Altcha,
            }
        );
        assert!(sign_in.captcha_is_solvable());
        assert_eq!(sign_in.step.action(), "Sign in");
        assert!(sign_in.step.takes_input());

        let mut section = Section::new();
        section.origin = "https://example.com".to_owned();
        section.begin().unwrap();
        section.discovery_failed("https://example.com is not a Fluxer instance");
        assert_eq!(
            section.error.as_deref(),
            Some("https://example.com is not a Fluxer instance")
        );
        let sign_in = section.sign_in.as_ref().unwrap();
        assert!(matches!(sign_in.step, Step::Failed(_)));
        assert!(!sign_in.step.takes_input());
        assert!(!sign_in.added());
        assert_eq!(sign_in.step.action(), "Try again");
    }

    #[test]
    fn a_captcha_yapfast_cannot_answer_is_shown_rather_than_answered() {
        let mut section = Section::new();
        section.origin = "https://example.com".to_owned();
        section.begin().unwrap();
        section.discovered(
            "https://self.hosted",
            Policy {
                captcha: CaptchaKind::Unsupported,
                ..policy()
            },
            account(),
        );
        let sign_in = section.sign_in.as_ref().unwrap();
        assert!(!sign_in.captcha_is_solvable());
        assert!(matches!(
            sign_in.step,
            Step::Credentials {
                captcha: CaptchaKind::Unsupported,
                ..
            }
        ));
    }

    #[test]
    fn every_step_says_what_its_button_does_and_whether_it_is_over() {
        for (step, action) in [
            (Step::Discovering, "Checking the instance…"),
            (Step::Mfa, "Continue"),
            (
                Step::Sso {
                    url: "https://x".to_owned(),
                },
                "Open the browser",
            ),
            (Step::Captcha, "Continue"),
            (Step::Age, "Continue"),
            (Step::Registration, "Create account"),
            (Step::Recovery, "Recover account"),
            (Step::Sudo, "Continue"),
        ] {
            assert_eq!(step.action(), action);
            assert!(!step.is_finished());
            assert!(step.takes_input() || !step.is_finished());
        }
        let failed = Step::Failed("no".to_owned());
        assert_eq!(failed.action(), "Try again");
        assert!(failed.is_finished());
        let done = Step::Done(Box::new(AccountRow {
            account: yapfast_core::fluxer::AccountId::of("https://fluxer.com"),
            origin: "https://fluxer.com".to_owned(),
            username: "ann".to_owned(),
            status: RowStatus::Connected,
        }));
        assert!(done.is_finished());
        assert_eq!(done.action(), "Done");
    }

    #[test]
    fn a_cancelled_sign_in_adds_nothing_and_a_finished_one_adds_a_row() {
        let mut section = Section::new();
        section.origin = "https://fluxer.com".to_owned();
        section.begin().unwrap();
        section.cancel();
        assert!(section.sign_in.is_none());
        assert!(section.is_empty());

        section.origin = "https://fluxer.com".to_owned();
        section.begin().unwrap();
        section.discovered("https://self.hosted", policy(), account());
        section.signed_in(AccountRow {
            account: yapfast_core::fluxer::AccountId::of("https://fluxer.com"),
            origin: "https://fluxer.com".to_owned(),
            username: "ann".to_owned(),
            status: RowStatus::Connected,
        });
        assert!(section.sign_in.is_none());
        assert_eq!(section.accounts.len(), 1);
        assert!(!section.is_empty());
        assert_eq!(section.accounts[0].status.describe(), "connected");
    }

    #[test]
    fn an_account_that_stopped_offers_to_sign_in_again() {
        let stopped = RowStatus::Stopped("the session expired".to_owned());
        assert!(stopped.offers_sign_in());
        assert_eq!(stopped.describe(), "stopped: the session expired");
        assert!(!RowStatus::Connected.offers_sign_in());
        assert_eq!(
            RowStatus::Waiting("the instance is down".to_owned()).describe(),
            "reconnecting: the instance is down"
        );
        assert_eq!(RowStatus::SigningIn.describe(), "signing in");
    }

    #[test]
    fn two_accounts_on_one_instance_are_two_rows_and_removing_one_keeps_the_other() {
        let mut section = Section::new();
        for username in ["ann", "bob"] {
            section.signed_in(AccountRow {
                account: yapfast_core::fluxer::AccountId::of("https://fluxer.com"),
                origin: "https://fluxer.com".to_owned(),
                username: username.to_owned(),
                status: RowStatus::Connected,
            });
        }
        assert_eq!(section.accounts.len(), 2);
        let removed = section.removed(0).expect("a row");
        assert_eq!(removed.username, "ann");
        assert_eq!(section.accounts.len(), 1);
        assert_eq!(section.accounts[0].username, "bob");
        assert!(section.removed(5).is_none());
    }

    #[test]
    fn the_identity_label_follows_the_instance() {
        assert_eq!(Identity::Username.label(), "User name");
        assert_eq!(Identity::Email.label(), "Email address");
        assert_eq!(Identity::Either.label(), "User name or email address");
        assert!(Identity::Email.is_email_field());
        assert!(!Identity::Either.is_email_field());
        assert!(Registration::Open.offers_sign_up());
        assert!(Registration::Invite.offers_sign_up());
        assert!(!Registration::Closed.offers_sign_up());
    }
}
