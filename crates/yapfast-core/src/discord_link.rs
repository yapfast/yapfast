//! Linking a Discord account by QR code or token before the chat backend starts or
//! while an existing account stays connected.

use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use yapfast_discord::{
    remote_auth::{self, Step, Stopped},
    service::LinkedSession,
    token,
};

use crate::runtime::{BackgroundRuntime, BackgroundTask};

/// Window messages are cloneable. Only the chat actor takes the live connection.
#[derive(Clone)]
#[cfg_attr(test, derive(Default))]
pub struct Connection(Arc<Mutex<Option<LinkedSession>>>);

impl Connection {
    pub(crate) fn take(self) -> anyhow::Result<LinkedSession> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or_else(|| anyhow::anyhow!("Discord login was already used"))
    }
}

/// How linking goes, for [`crate::application::Application::linking`].
#[derive(Clone)]
pub enum Progress {
    /// The code to show, as the address it carries.
    Code(String),
    /// Someone scanned it, by their username, and confirms on their phone.
    Scanned(String),
    /// Discord wants a captcha solved, on the page at this address.
    Captcha(String),
    /// The phone confirmed. Wait for the account's first READY.
    Checking,
    /// The account is linked and its login saved.
    Linked(Connection),
    /// The code expired before anyone confirmed it.
    Expired,
    /// No keyring is running on this Linux desktop to keep the login in: the
    /// screen offers to keep it in a file ([`keep_login_in_file`]), and
    /// [`crate::application::KEYRING_GUIDE`].
    NoKeyring,
    Failed(String),
}

/// Why the login couldn't be kept, or the link made. A locked keyring says
/// what to do in its own words.
fn failed(error: &anyhow::Error, pasted: bool) -> Progress {
    if let Some(closed) = error.downcast_ref::<yapfast_discord::gateway::Closed>()
        && closed.is_final()
    {
        return Progress::Failed(if closed.code == 4004 && pasted {
            "Discord rejected this token. Copy it again, or scan a code instead.".into()
        } else if closed.code == 4004 {
            "Discord rejected this login. Try scanning a new code.".into()
        } else {
            "Discord refused the Gateway configuration. Check for a Yapfast update.".into()
        });
    }
    match error.downcast_ref::<token::KeyringTrouble>() {
        Some(token::KeyringTrouble::Missing) => Progress::NoKeyring,
        Some(locked) => Progress::Failed(locked.to_string()),
        None => Progress::Failed(format!("Yapfast couldn't link Discord: {error}")),
    }
}

/// Keeps the Discord logins in a file only the person's user reads from now
/// on, as they chose where linking said no keyring is running. If it can't,
/// the link that follows says there's no keyring again.
pub fn keep_login_in_file() {
    if let Err(error) = token::keep_in_file() {
        tracing::warn!(
            failure = ?yapfast_discord::api::request_failure(&error),
            "could not keep the Discord login in a file"
        );
    }
}

/// Where the Discord login is kept, as the settings say it. The interface
/// translates it where it shows it (`tr` there), since it is sent once.
pub fn login_storage() -> &'static str {
    if token::kept_in_file() {
        crate::i18n::later(
            "The Discord token is stored in a file on this computer that only your user can read.",
        )
    } else {
        crate::i18n::later("The Discord token is stored in the OS credential store.")
    }
}

/// Dropping the task cancels linking.
pub fn start(
    runtime: &BackgroundRuntime,
    pasted: Option<String>,
) -> (BackgroundTask<()>, UnboundedReceiver<Progress>) {
    let (sender, progress) = mpsc::unbounded_channel();
    let task = runtime.spawn(run(pasted, move |step| {
        let _ = sender.send(step);
    }));
    (task, progress)
}

/// Links an account, telling `progress` how it goes until it ends.
async fn run(pasted: Option<String>, progress: impl Fn(Progress)) {
    // Before a code shows: one confirmed starts a session on Discord that
    // would be lost with a login that can't be kept.
    if let Err(error) = token::check() {
        return progress(failed(&error, pasted.is_some()));
    }
    let was_pasted = pasted.is_some();
    let linked = if let Some(pasted) = pasted {
        LinkedSession::confirm_pasted(&pasted).await
    } else {
        let login = remote_auth::link(|step| {
            progress(match step {
                Step::Code(address) => Progress::Code(address),
                Step::Scanned { name, .. } => Progress::Scanned(name),
                Step::Captcha(page) => Progress::Captcha(page),
            });
        })
        .await;
        match login {
            Ok(login) => {
                progress(Progress::Checking);
                LinkedSession::confirm_qr(login).await
            }
            Err(error) => Err(error),
        }
    };
    progress(match linked {
        Ok(session) => Progress::Linked(Connection(Arc::new(Mutex::new(Some(session))))),
        Err(error) => match error.downcast_ref::<Stopped>() {
            Some(Stopped::Expired) => Progress::Expired,
            Some(stopped) => Progress::Failed(stopped.to_string()),
            None => {
                tracing::warn!(
                    failure = ?yapfast_discord::api::request_failure(&error),
                    close_code = error.downcast_ref::<yapfast_discord::gateway::Closed>().map(|closed| closed.code),
                    "could not link Discord"
                );
                failed(&error, was_pasted)
            }
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(code: u16, pasted: bool) -> String {
        let closed = yapfast_discord::gateway::Closed {
            code,
            reason: String::new(),
        };
        match failed(&anyhow::Error::new(closed), pasted) {
            Progress::Failed(message) => message,
            _ => panic!("{code} fails"),
        }
    }

    #[test]
    fn a_rejected_token_asks_for_the_token_again_and_a_rejected_code_for_a_new_code() {
        assert_eq!(
            message(4004, true),
            "Discord rejected this token. Copy it again, or scan a code instead."
        );
        assert_eq!(
            message(4004, false),
            "Discord rejected this login. Try scanning a new code."
        );
    }
}
