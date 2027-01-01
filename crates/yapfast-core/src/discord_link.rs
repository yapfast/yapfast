//! Linking a Discord account by QR code or token before the chat backend starts or
//! while an existing account stays connected.

use anyhow::Context;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::{self, UnboundedReceiver};
use yapfast_discord::{
    api::{Api, Refused},
    import,
    remote_auth::{self, Step, Stopped},
    service::LinkedSession,
    token,
};

use crate::runtime::{BackgroundRuntime, BackgroundTask};

mod importing;
pub use importing::{Cancellation, saves_pending};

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
    /// A validated import finished, with counts and any partial failures.
    Imported(String),
    ImportSaveStarted,
    ImportSaveFinished {
        linked: bool,
    },
    /// Cancellation has finished or the save grace period has expired.
    ImportCancelled {
        message: String,
        linked: bool,
        save_pending: bool,
    },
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

/// Starts importing the accounts the vanilla Discord client keeps on this
/// device, on `runtime`. Each login found is checked against Discord and
/// linked beside any account already there; the result arrives on the
/// receiver as save progress and a terminal outcome. Request cancellation through
/// the returned handle and keep the task until it reports. After the grace period,
/// a pending save's completion can still arrive, including after a replacement run.
pub fn import(
    runtime: &BackgroundRuntime,
) -> (
    BackgroundTask<()>,
    UnboundedReceiver<Progress>,
    Cancellation,
) {
    let (sender, progress) = mpsc::unbounded_channel();
    let report = move |step| {
        let _ = sender.send(step);
    };
    let cancel = Cancellation::default();
    (
        runtime.spawn(run_import(cancel.clone(), report)),
        progress,
        cancel,
    )
}

/// Finds the vanilla client's logins, links the ones Discord still accepts,
/// and tells `progress` how it went. A login the client holds but Discord has
/// logged out is skipped, not an error.
async fn run_import(cancel: Cancellation, progress: impl Fn(Progress) + Clone + Send + 'static) {
    let cancelled = || {
        progress(Progress::ImportCancelled {
            message: "Import cancelled.".into(),
            linked: false,
            save_pending: false,
        });
    };
    // Filesystem reads and DPAPI must not occupy the network worker threads.
    let discovery = tokio::select! {
        biased;
        _ = cancel.cancelled() => return cancelled(),
        result = tokio::task::spawn_blocking(import::discover) => match importing::discovery_result(result) {
            Ok(discovery) => discovery,
            Err(error) => return progress(Progress::Failed(error.to_string())),
        },
    };
    if !discovery.accounts.is_empty() {
        match Api::anonymous() {
            Ok(api) => tokio::select! {
                biased;
                _ = cancel.cancelled() => return cancelled(),
                _ = api.learn_build_number() => {},
            },
            Err(error) => tracing::warn!(
                error = format!("{error:#}"),
                "could not prepare Discord build-number lookup"
            ),
        }
    }
    let save_progress = progress.clone();
    let linked = importing::run(
        discovery,
        |candidate| async move {
            // A stalled request must not leave the sign-in screen waiting forever.
            tokio::time::timeout(std::time::Duration::from_secs(30), async move {
                let token = token::clean(&candidate.token)
                    .context(importing::Failure::Invalid)?
                    .to_string();
                let api = Api::new(token.clone()).context(importing::Failure::Client)?;
                let me = api.me().await.map_err(|error| {
                    let cause = match error.downcast_ref::<Refused>() {
                        Some(Refused(status)) => importing::Failure::refused(status.as_u16()),
                        None => importing::Failure::Network,
                    };
                    error.context(cause)
                })?;
                Ok(importing::Validated {
                    id: me.id,
                    token,
                    username: me.username,
                    name: me.global_name.unwrap_or_default(),
                })
            })
            .await
            .map_err(|error| anyhow::Error::new(error).context(importing::Failure::Timeout))?
        },
        move |account| {
            let progress = save_progress.clone();
            importing::save_in_background(
                move || token::adopt(&account.token, &account.username, &account.name),
                move |step| {
                    progress(match step {
                        importing::SaveProgress::Started => Progress::ImportSaveStarted,
                        importing::SaveProgress::Finished { linked } => {
                            Progress::ImportSaveFinished { linked }
                        }
                    });
                },
            )
        },
        cancel,
    )
    .await;
    progress(match linked {
        Ok(summary) if summary.cancelled => Progress::ImportCancelled {
            message: summary.message(),
            linked: summary.linked > 0,
            save_pending: summary.save_pending,
        },
        Ok(summary) => Progress::Imported(summary.message()),
        Err(error) => Progress::Failed(error.to_string()),
    });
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
