//! A Fluxer sign-in, as core keeps it between the window's requests.
//!
//! The window has its own copy of this state, which is what it draws. This one
//! is the core's: it is what a request is checked against, so a `SignIn` for an
//! origin that was never discovered is refused rather than reaching the network,
//! and what an answer is kept in until the account is stored.

use crate::fluxer::AccountId;

/// Which step a sign-in is on, in the terms the window uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Asking the instance what it offers.
    Discovering,
    /// Typing a name and a password.
    Credentials,
    /// Typing a code from an authenticator app.
    Mfa,
    /// Signed in.
    Done,
    /// Stopped, for the reason to show.
    Failed,
}

/// A sign-in core knows about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignIn {
    /// The origin, normalised, as discovery named it.
    pub origin: String,
    /// Which account it settles on.
    pub account: AccountId,
    /// Where it has got to.
    pub step: Step,
    /// What the person typed into the open step's field.
    pub text: String,
    /// Whether an instance on this machine's network was allowed.
    pub allow_local: bool,
    /// What went wrong, when something did.
    pub error: Option<String>,
}

impl SignIn {
    /// A sign-in that has asked for its instance's discovery document.
    #[must_use]
    pub fn discovering(origin: &str, account: AccountId, allow_local: bool) -> Self {
        Self {
            origin: origin.to_owned(),
            account,
            step: Step::Discovering,
            text: String::new(),
            allow_local,
            error: None,
        }
    }

    /// The instance described itself, so a password can be asked for.
    pub fn discovered(&mut self, origin: &str, account: AccountId) {
        origin.clone_into(&mut self.origin);
        self.account = account;
        self.step = Step::Credentials;
        self.error = None;
    }

    /// A second factor is needed.
    pub fn needs_mfa(&mut self) {
        self.step = Step::Mfa;
        self.text.clear();
        self.error = None;
    }

    /// The sign-in finished, and the account is listed.
    pub fn signed_in(&mut self) {
        self.step = Step::Done;
        self.text.clear();
        self.error = None;
    }

    /// The sign-in cannot go on, with what to show.
    pub fn refused(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.step = Step::Failed;
        self.text.clear();
        self.error = Some(reason);
    }

    /// Whether the sign-in may be sent a password.
    #[must_use]
    pub const fn wants_password(&self) -> bool {
        matches!(self.step, Step::Credentials)
    }

    /// What the section says under the field.
    #[must_use]
    pub fn describe(&self) -> String {
        match &self.step {
            Step::Discovering => format!("Asking {} what it offers…", self.origin),
            Step::Credentials => format!("Sign in to {}", self.origin),
            Step::Mfa => "Enter the code from your authenticator app.".to_owned(),
            Step::Done => format!("Signed in to {}", self.origin),
            Step::Failed => self
                .error
                .clone()
                .unwrap_or_else(|| "The sign-in did not finish.".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> AccountId {
        AccountId::new()
    }

    #[test]
    fn a_sign_in_walks_its_steps_and_keeps_no_code() {
        let account = account();
        let mut sign_in = SignIn::discovering("https://fluxer.com", account, false);
        assert_eq!(sign_in.step, Step::Discovering);
        assert!(!sign_in.wants_password());
        assert!(sign_in.describe().contains("fluxer.com"));

        sign_in.discovered("https://fluxer.com", account);
        assert_eq!(sign_in.step, Step::Credentials);
        assert!(sign_in.wants_password());

        // A code is typed, then asked for again: what was typed is dropped.
        sign_in.text = "123456".to_owned();
        sign_in.needs_mfa();
        assert_eq!(sign_in.step, Step::Mfa);
        assert!(sign_in.text.is_empty());
        assert_eq!(
            sign_in.describe(),
            "Enter the code from your authenticator app."
        );

        sign_in.text = "123456".to_owned();
        sign_in.signed_in();
        assert_eq!(sign_in.step, Step::Done);
        // Nothing typed survives the end of a sign-in.
        assert!(sign_in.text.is_empty());
    }

    #[test]
    fn a_refused_sign_in_says_why_and_takes_no_password() {
        let account = account();
        let mut sign_in = SignIn::discovering("https://fluxer.com", account, true);
        sign_in.discovered("https://fluxer.com", account);
        sign_in.text = "a password".to_owned();
        sign_in.refused("the password is wrong");
        assert_eq!(sign_in.step, Step::Failed);
        assert!(!sign_in.wants_password());
        assert_eq!(sign_in.describe(), "the password is wrong");
        assert!(sign_in.text.is_empty());
        assert!(sign_in.allow_local);
    }

    #[test]
    fn a_failed_sign_in_with_no_reason_still_says_something() {
        let mut sign_in = SignIn::discovering("https://x.test", account(), false);
        sign_in.step = Step::Failed;
        assert_eq!(sign_in.describe(), "The sign-in did not finish.");
    }
}
