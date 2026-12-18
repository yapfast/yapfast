//! Bots' buttons, select menus and forms used as this account, apps'
//! commands run and autocompleted, and the gateway's word on each, by its
//! nonce. See docs/discord/messages.md, "Bots' buttons, menus and forms" and
//! "Sending apps' commands". Each interaction comes from a click, a submit,
//! a command sent or a keystroke; none is sent again on its own.

use super::*;
use crate::chat::{CommandRun, Interaction};
use yapfast_discord::interactions::{self, CommandUse, Interaction as DiscordInteraction};

/// What a message says under the control that failed, as Discord's client.
const FAILED: &str = "This interaction failed";

/// Discord's client says this when a control is clicked faster than
/// Discord takes.
const TOO_FAST: &str = "Slow down! You're clicking too fast.";

/// Why an interaction Discord didn't take failed, as Discord's client says
/// it: a refusal in its words, anything else in Yapfast's.
fn refused(error: &anyhow::Error) -> String {
    tracing::debug!(failure = ?yapfast_discord::api::request_failure(error), "Discord refused an interaction");
    match error.downcast_ref::<yapfast_discord::api::Refused>() {
        Some(refused) if refused.rate_limited() => TOO_FAST.to_owned(),
        Some(_) => FAILED.to_owned(),
        // Not connected, a file not read, or asked too often: Yapfast's.
        None => error.to_string(),
    }
}

/// Carries out an interaction command, or gives back any other.
pub(super) fn command(
    command: Command,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) -> Option<Command> {
    let Command::Discord(command) = command else {
        return Some(command);
    };
    match command {
        DiscordCommand::Interact(interaction) => {
            interact(interaction, discord, events);
            None
        }
        DiscordCommand::RunCommand(run) => {
            run_command(*run, discord, events);
            None
        }
        DiscordCommand::Autocomplete(run) => {
            autocomplete(*run, discord, events);
            None
        }
        command => Some(Command::Discord(command)),
    }
}

/// Sends `interaction`, streaming any files a form carries, then says if
/// Discord refused it, or if the gateway never answered it. The answer
/// itself comes as a live event; see [`live`].
fn interact(
    interaction: Box<Interaction>,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) {
    let nonce = interaction.nonce().to_owned();
    let discord = match discord {
        Ok(discord) => discord.clone(),
        Err(why) => {
            let _ = events.send(Event::InteractionFailed {
                nonce,
                reason: why.to_owned(),
            });
            return;
        }
    };
    let events = events.clone();
    tokio::spawn(async move {
        let (interaction, paths) = for_discord(*interaction);
        let sent = if paths.is_empty() {
            discord.interact(&interaction).await
        } else {
            discord.submit_form(&interaction, paths).await
        };
        match sent {
            Ok(true) => {}
            Ok(false) => {
                let _ = events.send(Event::InteractionSettled(nonce));
            }
            Err(error) => {
                let _ = events.send(Event::InteractionFailed {
                    nonce,
                    reason: refused(&error),
                });
            }
        }
    });
}

/// Streams the command's files before sending it, then reports a refusal
/// or missing answer as [`interact`] does.
fn run_command(run: CommandRun, discord: Result<&Discord, &str>, events: &UnboundedSender<Event>) {
    let nonce = run.nonce.clone();
    let failed = |reason: String| Event::InteractionFailed {
        nonce: nonce.clone(),
        reason,
    };
    let discord = match discord {
        Ok(discord) => discord.clone(),
        Err(why) => {
            let _ = events.send(failed(why.to_owned()));
            return;
        }
    };
    let (command, paths) = match command_use(run) {
        Ok(found) => found,
        Err(why) => {
            let _ = events.send(failed(why.to_owned()));
            return;
        }
    };
    let events = events.clone();
    tokio::spawn(async move {
        match discord.run_command(command, paths).await {
            Ok(true) => {}
            Ok(false) => {
                let _ = events.send(Event::InteractionSettled(nonce));
            }
            Err(error) => {
                let _ = events.send(Event::InteractionFailed {
                    nonce,
                    reason: refused(&error),
                });
            }
        }
    });
}

/// Asks an app for its choices for the option being typed, and passes them
/// on if this is still the newest autocomplete when they come. A failed one
/// gives nothing: the choices already shown stay.
fn autocomplete(run: CommandRun, discord: Result<&Discord, &str>, events: &UnboundedSender<Event>) {
    let Ok(discord) = discord else { return };
    let Ok((mut command, _)) = command_use(run) else {
        return;
    };
    command.files.clear();
    let discord = discord.clone();
    let events = events.clone();
    tokio::spawn(async move {
        let nonce = command.nonce.clone();
        match discord.autocomplete(command).await {
            Ok(Some(choices)) => {
                let _ = events.send(Event::AutocompleteChoices { nonce, choices });
            }
            Ok(None) => {}
            Err(error) => {
                tracing::trace!(failure = ?yapfast_discord::api::request_failure(&error), "Discord autocomplete failed");
            }
        }
    });
}

/// A command to send, with the paths of its files, or why it can't go.
fn command_use(
    CommandRun {
        nonce,
        room,
        application,
        command,
        options,
        target,
        files,
    }: CommandRun,
) -> Result<(CommandUse, Vec<PathBuf>), &'static str> {
    let (guild, channel) = discord::parse_room(&room).ok_or("Open a Discord channel first.")?;
    if files.len() > MAX_COMMAND_FILES {
        return Err("A command carries up to 25 files.");
    }
    let names = files
        .iter()
        .map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .ok_or("Choose a file to send.")
        })
        .collect::<Result<_, _>>()?;
    Ok((
        CommandUse {
            nonce,
            guild: (guild != discord::DM_GUILD).then(|| guild.to_owned()),
            channel: channel.to_owned(),
            application,
            command,
            options,
            target,
            files: names,
        },
        files,
    ))
}

/// The most files one interaction carries, as docs.discord.food gives it.
const MAX_COMMAND_FILES: usize = 25;

fn for_discord(interaction: Interaction) -> (DiscordInteraction, Vec<PathBuf>) {
    let mut paths = Vec::new();
    let wire = match interaction {
        Interaction::Component {
            nonce,
            guild,
            channel,
            message,
            message_flags,
            application,
            component_type,
            custom_id,
            values,
        } => DiscordInteraction::Component {
            nonce,
            guild,
            channel,
            message,
            message_flags,
            application,
            component_type,
            custom_id,
            values,
        },
        Interaction::Modal {
            nonce,
            guild,
            channel,
            application,
            id,
            custom_id,
            components,
            files,
        } => {
            paths = files;
            DiscordInteraction::Modal {
                nonce,
                guild,
                channel,
                application,
                id,
                custom_id,
                components,
                files: paths
                    .iter()
                    .map(|path| {
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "file".into())
                    })
                    .collect(),
            }
        }
    };
    (wire, paths)
}

/// Turns the gateway's word on an interaction, or on app commands, into its
/// event, or gives back any other live event.
pub(super) fn live(live: Live, events: &UnboundedSender<Event>) -> Option<Live> {
    let event = match live {
        Live::InteractionCreated { nonce, id } => Event::InteractionCreated { nonce, id },
        Live::InteractionSuccess { nonce } => Event::InteractionSucceeded(nonce),
        Live::InteractionFailure { nonce, reason } => Event::InteractionFailed {
            nonce,
            reason: interactions::failure_reason(reason).into(),
        },
        Live::InteractionModal(form) => Event::InteractionModal(form),
        Live::InteractionPage(page) => Event::InteractionFailed {
            nonce: page["nonce"].as_str().unwrap_or_default().to_owned(),
            reason: "This app opens a page Yapfast can't show. Use it in Discord.".into(),
        },
        // Only the newest autocomplete's, which [`autocomplete`] passes on.
        Live::AutocompleteChoices { .. } => return None,
        Live::CommandIndexStale(stale) => Event::CommandIndexChanged {
            guild: match stale {
                yapfast_discord::commands::Stale::Guild { guild, .. } => Some(guild),
                yapfast_discord::commands::Stale::All | yapfast_discord::commands::Stale::User => {
                    None
                }
            },
        },
        other => return Some(other),
    };
    let _ = events.send(event);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(room: &str, files: Vec<PathBuf>) -> CommandRun {
        CommandRun {
            nonce: "5".into(),
            room: room.into(),
            application: "9".into(),
            command: Arc::new(serde_json::json!({"id": "30", "name": "upload"})),
            options: serde_json::json!([{"type": 11, "name": "file", "value": "0"}]),
            target: None,
            files,
        }
    }

    #[test]
    fn a_command_is_sent_where_it_was_typed_with_its_files_named() {
        let (command, paths) = command_use(run(
            &discord::room_id("1", "2"),
            vec!["/tmp/a b.png".into()],
        ))
        .unwrap();
        assert_eq!(command.guild.as_deref(), Some("1"));
        assert_eq!(command.channel, "2");
        assert_eq!(command.files, ["a b.png"]);
        assert_eq!(paths, [PathBuf::from("/tmp/a b.png")]);
        let (command, _) =
            command_use(run(&discord::room_id(discord::DM_GUILD, "3"), vec![])).unwrap();
        assert_eq!(command.guild, None);
        assert!(command_use(run("matrix:!room", vec![])).is_err());
    }
}
