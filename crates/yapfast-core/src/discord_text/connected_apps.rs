//! Settings' Connected Apps: listing the accounts linked to the Discord
//! account and the apps it authorized, changing and unlinking those
//! accounts, linking new ones and taking back an app's authorization. See
//! "Connected Apps" in docs/discord/people.md.

use yapfast_discord::connected_apps::{Authorization, Connection};

use super::*;
use crate::chat::{AuthorizedApp, ConnectedApps, LinkedAccount};

/// Carries out a Connected Apps command, or gives back any other.
pub(super) fn command(
    command: Command,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) -> Option<Command> {
    let Command::Discord(command) = command else {
        return Some(command);
    };
    let events = events.clone();
    let discord = match (&command, discord) {
        (
            DiscordCommand::LoadConnectedApps
            | DiscordCommand::SetLinkedAccount { .. }
            | DiscordCommand::RemoveLinkedAccount { .. }
            | DiscordCommand::LinkAccount { .. }
            | DiscordCommand::Deauthorize { .. },
            discord,
        ) => discord.cloned(),
        _ => return Some(Command::Discord(command)),
    };
    match command {
        DiscordCommand::LoadConnectedApps => {
            let Ok(discord) = discord else {
                let _ = events.send(Event::ConnectedAppsLoaded(Err(why(discord))));
                return None;
            };
            tokio::spawn(async move {
                let result = discord
                    .connected_apps()
                    .await
                    .map(|(accounts, apps)| ConnectedApps {
                        accounts: accounts.into_iter().map(linked_account).collect(),
                        apps: apps.into_iter().map(authorized_app).collect(),
                    })
                    .map_err(|error| {
                        tracing::warn!(
                            failure = ?yapfast_discord::api::request_failure(&error),
                            "could not list connected apps"
                        );
                        format!("Couldn't load your connections: {error}")
                    });
                let _ = events.send(Event::ConnectedAppsLoaded(result));
            });
        }
        DiscordCommand::SetLinkedAccount {
            kind,
            id,
            on_profile,
            show_activity,
        } => {
            let Ok(discord) = discord else {
                let result = Err(why(discord));
                let _ = events.send(Event::LinkedAccountChanged { kind, id, result });
                return None;
            };
            tokio::spawn(async move {
                let result = discord
                    .set_connection(&kind, &id, on_profile, show_activity)
                    .await
                    .map(|connection| Some(linked_account(connection)))
                    .map_err(|error| format!("Couldn't change that connection: {error}"));
                let _ = events.send(Event::LinkedAccountChanged { kind, id, result });
            });
        }
        DiscordCommand::RemoveLinkedAccount { kind, id } => {
            let Ok(discord) = discord else {
                let result = Err(why(discord));
                let _ = events.send(Event::LinkedAccountChanged { kind, id, result });
                return None;
            };
            tokio::spawn(async move {
                let result = discord
                    .remove_connection(&kind, &id)
                    .await
                    .map(|()| None)
                    .map_err(|error| format!("Couldn't remove that connection: {error}"));
                let _ = events.send(Event::LinkedAccountChanged { kind, id, result });
            });
        }
        DiscordCommand::LinkAccount { kind } => {
            let Ok(discord) = discord else {
                let result = Err(why(discord));
                let _ = events.send(Event::LinkAccountAt { kind, result });
                return None;
            };
            tokio::spawn(async move {
                let result = discord
                    .authorize_connection(&kind)
                    .await
                    .map_err(|error| format!("Couldn't start linking: {error}"));
                let _ = events.send(Event::LinkAccountAt { kind, result });
            });
        }
        DiscordCommand::Deauthorize { id } => {
            let Ok(discord) = discord else {
                let result = Err(why(discord));
                let _ = events.send(Event::Deauthorized { id, result });
                return None;
            };
            tokio::spawn(async move {
                let result = discord
                    .deauthorize(&id)
                    .await
                    .map_err(|error| format!("Couldn't deauthorise that app: {error}"));
                let _ = events.send(Event::Deauthorized { id, result });
            });
        }
        other => return Some(Command::Discord(other)),
    }
    None
}

fn why(discord: Result<Discord, &str>) -> String {
    discord.err().unwrap_or("Discord isn't linked.").to_owned()
}

fn linked_account(connection: Connection) -> LinkedAccount {
    LinkedAccount {
        has_activity: connection.has_activity(),
        id: connection.id,
        kind: connection.kind,
        name: connection.name,
        verified: connection.verified,
        revoked: connection.revoked,
        on_profile: connection.on_profile,
        show_activity: connection.show_activity,
    }
}

fn authorized_app(app: Authorization) -> AuthorizedApp {
    AuthorizedApp {
        id: app.id,
        name: app.name,
        description: app.description,
        icon: app.icon,
        permissions: app.permissions,
        authorized_ms: app.authorized_ms,
        terms_url: app.terms_url,
        privacy_url: app.privacy_url,
    }
}
