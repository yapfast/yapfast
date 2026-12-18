//! Linking a Discord account by QR code, or by a token the person pastes,
//! beside the chat backend, so a build without Matrix can link before
//! anything else runs. The login goes into the OS credential store beside
//! the accounts already linked, and becomes the active one; see
//! `yapfast_discord::remote_auth` and `yapfast_discord::token`.

use tokio::sync::mpsc::{self, UnboundedReceiver};
use yapfast_discord::{
    api::{Api, Refused},
    remote_auth::{self, Step, Stopped},
    token,
};

use crate::runtime::{BackgroundRuntime, BackgroundTask};

/// How linking goes, for [`crate::application::Application::linking`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// The code to show, as the address it carries.
    Code(String),
    /// Someone scanned it, by their username, and confirms on their phone.
    Scanned(String),
    /// Discord wants a captcha solved, on the page at this address.
    Captcha(String),
    /// The account is linked and its login saved.
    Linked,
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
fn failed(error: &anyhow::Error) -> Progress {
    match error.downcast_ref::<token::KeyringTrouble>() {
        Some(token::KeyringTrouble::Missing) => Progress::NoKeyring,
        Some(locked) => Progress::Failed(locked.to_string()),
        None => Progress::Failed(format!("Yapfast couldn't link Discord: {error}")),
    }
}

fn store_login(login: &str, origin: token::Origin) -> Progress {
    match token::store_as(login, origin) {
        Ok(()) => Progress::Linked,
        Err(error) => {
            if token::kept_in_file() {
                tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "login file update failed");
            }
            failed(&error)
        }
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

/// Starts linking an account on `runtime`: by QR code, or with `token`
/// when the person pasted one. Its progress arrives on the receiver until it
/// ends, and dropping the task stops it.
pub fn start(
    runtime: &BackgroundRuntime,
    token: Option<String>,
) -> (BackgroundTask<()>, UnboundedReceiver<Progress>) {
    let (sender, progress) = mpsc::unbounded_channel();
    let report = move |step| {
        let _ = sender.send(step);
    };
    let task = match token {
        Some(token) => runtime.spawn(with_token(token, report)),
        None => runtime.spawn(run(report)),
    };
    (task, progress)
}

/// Links the account a pasted token belongs to, once Discord accepts it.
async fn with_token(token: String, progress: impl Fn(Progress)) {
    let token = match token::clean(&token) {
        Ok(token) => token,
        Err(error) => return progress(Progress::Failed(error.to_string())),
    };
    if let Err(error) = token::check() {
        return progress(failed(&error));
    }
    let checked = async {
        let api = Api::new(token.clone())?;
        api.learn_build_number().await;
        api.me().await
    };
    progress(match checked.await {
        Ok(_) => store_login(&token, token::Origin::Pasted),
        Err(error) => match error.downcast_ref::<Refused>() {
            Some(Refused(status)) if status.as_u16() == 401 => {
                Progress::Failed("Discord didn't accept that token.".into())
            }
            _ => {
                tracing::warn!(
                    failure = ?yapfast_discord::api::request_failure(&error),
                    "token verification failed"
                );
                failed(&error)
            }
        },
    });
}

/// Links an account, telling `progress` how it goes until it ends.
async fn run(progress: impl Fn(Progress)) {
    // Before a code shows: one confirmed starts a session on Discord that
    // would be lost with a login that can't be kept.
    if let Err(error) = token::check() {
        return progress(failed(&error));
    }
    let linked = remote_auth::link(|step| {
        progress(match step {
            Step::Code(address) => Progress::Code(address),
            Step::Scanned { name, .. } => Progress::Scanned(name),
            Step::Captcha(page) => Progress::Captcha(page),
        });
    })
    .await;
    progress(match linked {
        Ok(login) => store_login(&login, token::Origin::Qr),
        Err(error) => match error.downcast_ref::<Stopped>() {
            Some(Stopped::Expired) => Progress::Expired,
            Some(stopped) => Progress::Failed(stopped.to_string()),
            None => {
                tracing::warn!(failure = ?yapfast_discord::api::request_failure(&error), "QR login failed");
                failed(&error)
            }
        },
    });
}
