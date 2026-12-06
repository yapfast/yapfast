//! Joining a Discord server by an invite: Join a Server, from the "+" at the
//! foot of the server rail, takes a pasted link or code, and a clicked
//! invite link opens the same dialog with it. Either looks the invite up
//! and shows its server before anyone joins; joining waits for the click.

use super::*;
use crate::chat::{InvitePreview, JoinedServer};

/// The Join a Server dialog, while it's open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JoinDialog {
    /// The code of the invite looked up or shown.
    pub code: Option<String>,
    /// What the invite shows, once Discord answered.
    pub preview: Option<InvitePreview>,
    /// This account is in the server already, so the dialog opens it.
    pub member: bool,
    /// A clicked invite link opened the dialog, which then has no field.
    pub from_link: bool,
    pub resolving: bool,
    pub joining: bool,
    /// The page with the captcha Discord asked for before joining.
    pub captcha: Option<String>,
    pub error: Option<String>,
}

impl Application {
    pub(super) fn open_discover(&mut self) -> Vec<Effect> {
        if !self.state.discord_online && !self.state.preview {
            return vec![];
        }
        let mut effects = Vec::new();
        if self.state.navigation != Navigation::DirectMessages {
            effects.extend(self.navigate(Navigation::DirectMessages));
        }
        effects.extend(self.open_dm_screen(DmScreen::Discover));
        if self.state.discover.is_none() {
            self.state.discover = Some(DiscoverState::default());
        }
        effects.extend(self.discover_search(false));
        effects
    }

    pub(super) fn discover_category(&mut self, category: u32) -> Vec<Effect> {
        if let Some(discover) = &mut self.state.discover {
            if discover.category == category && !discover.guilds.is_empty() && !discover.loading {
                return vec![];
            }
            discover.category = category;
            discover.error = None;
        }
        self.discover_search(false)
    }

    pub(super) fn discover_search(&mut self, more: bool) -> Vec<Effect> {
        let Some(discover) = self.state.discover.as_mut() else {
            return vec![];
        };
        if more && (discover.loading || (discover.guilds.len() as u64) >= discover.total) {
            return vec![];
        }
        let offset = if more {
            discover.guilds.len() as u32
        } else {
            discover.guilds.clear();
            discover.total = 0;
            0
        };
        discover.loading = true;
        discover.error = None;
        let category = (discover.category > 0).then_some(discover.category);
        let query = discover.query.trim().to_owned();
        if self.state.preview {
            discover.loading = false;
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::DiscoverServers {
                category,
                query,
                offset,
            },
        ))]
    }

    pub(super) fn discover_loaded(
        &mut self,
        category: Option<u32>,
        query: String,
        offset: u32,
        result: Result<chat::DiscoveryPage, String>,
    ) {
        let Some(discover) = self.state.discover.as_mut() else {
            return;
        };
        if (discover.category > 0).then_some(discover.category) != category
            || discover.query.trim() != query.trim()
        {
            return;
        }
        discover.loading = false;
        match result {
            Ok(page) => {
                discover.total = page.total;
                if offset == 0 {
                    discover.guilds = page.guilds;
                } else {
                    for guild in page.guilds {
                        if !discover.guilds.iter().any(|known| known.id == guild.id) {
                            discover.guilds.push(guild);
                        }
                    }
                }
                discover.error = None;
            }
            Err(error) => discover.error = Some(error),
        }
    }

    pub(super) fn open_discovered_server(&mut self, guild_id: String) -> Vec<Effect> {
        let server_id = discord::server_id(&guild_id);
        if self
            .state
            .servers
            .iter()
            .any(|server| server.id == server_id)
        {
            return self.navigate(Navigation::Server(server_id));
        }
        let vanity = self
            .state
            .discover
            .as_ref()
            .and_then(|discover| discover.guilds.iter().find(|guild| guild.id == guild_id))
            .and_then(|guild| guild.vanity_url.clone());
        let url = match vanity {
            Some(code) => format!("https://discord.gg/{code}"),
            None => format!("https://discord.com/servers/{guild_id}"),
        };
        vec![Effect::OpenPage(url)]
    }

    /// Opens Join a Server, empty; nothing without a linked Discord account.
    pub(super) fn open_join(&mut self) -> Vec<Effect> {
        if self.state.discord_online || self.state.preview {
            self.state.join = Some(JoinDialog::default());
        }
        vec![]
    }

    /// A changed link invalidates the preview and any lookup still in flight.
    pub(super) fn edit_invite(&mut self, typed: &str) -> Vec<Effect> {
        if let Some(join) = &mut self.state.join
            && !join.from_link
            && !join.joining
            && join.code != typed_code(typed)
        {
            *join = JoinDialog::default();
        }
        vec![]
    }

    /// Looks up the invite in what someone typed or pasted into Join a
    /// Server.
    pub(super) fn find_invite(&mut self, typed: String) -> Vec<Effect> {
        let Some(join) = self.state.join.as_mut().filter(|join| !join.joining) else {
            return vec![];
        };
        let Some(code) = typed_code(&typed) else {
            join.error = Some("Paste an invite link, such as https://discord.gg/yapfast.".into());
            return vec![];
        };
        *join = JoinDialog {
            code: Some(code.clone()),
            resolving: true,
            ..JoinDialog::default()
        };
        self.resolve(code, Some(typed))
    }

    /// Opens the dialog for a clicked invite link, by its code, and looks
    /// the invite up.
    pub(super) fn open_invite_link(&mut self, code: String) -> Vec<Effect> {
        if !self.state.discord_online && !self.state.preview {
            return vec![];
        }
        self.state.join = Some(JoinDialog {
            code: Some(code.clone()),
            from_link: true,
            resolving: true,
            ..JoinDialog::default()
        });
        self.resolve(code, None)
    }

    fn resolve(&self, code: String, typed: Option<String>) -> Vec<Effect> {
        if self.state.preview {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::ResolveInvite { code, typed },
        ))]
    }

    pub(super) fn invite_resolved(
        &mut self,
        code: String,
        result: Result<InvitePreview, String>,
    ) -> Vec<Effect> {
        let Some(join) = self
            .state
            .join
            .as_mut()
            .filter(|join| join.resolving && join.code.as_ref() == Some(&code))
        else {
            return vec![];
        };
        join.resolving = false;
        let preview = match result {
            Ok(preview) => preview,
            Err(error) => {
                join.error = Some(error);
                return vec![];
            }
        };
        join.member = self
            .state
            .servers
            .iter()
            .any(|server| server.id == preview.server);
        // A clicked link to a server this account is in goes there, as in
        // Discord.
        if join.member && join.from_link {
            return self.open_joined(&preview.server, preview.room);
        }
        join.preview = Some(preview);
        vec![]
    }

    /// Opens the invite the dialog shows in the browser, where Discord's
    /// web app joins it, and its channel here once the server lists; or
    /// opens the server for a member. Accounts were signed out everywhere
    /// after an in-app join, so `DiscordCommand::JoinServer`, with the
    /// captcha step and the onboarding it opens below, is left unreached
    /// until it matches Discord's client.
    pub(super) fn join_server(&mut self) -> Vec<Effect> {
        let Some(join) = self.state.join.as_mut().filter(|join| !join.joining) else {
            return vec![];
        };
        let Some(preview) = join.preview.clone() else {
            return vec![];
        };
        if join.member {
            return self.open_joined(&preview.server, preview.room);
        }
        if self.state.preview {
            return vec![];
        }
        self.state.join = None;
        self.pending_open = Some(preview.room);
        vec![Effect::OpenPage(format!(
            "https://discord.gg/{}",
            preview.code
        ))]
    }

    pub(super) fn join_captcha(&mut self, code: String, page: String) -> Vec<Effect> {
        let Some(join) = self
            .state
            .join
            .as_mut()
            .filter(|join| join.joining && join.code.as_ref() == Some(&code))
        else {
            return vec![];
        };
        join.captcha = Some(page.clone());
        vec![Effect::OpenPage(page)]
    }

    /// Opens the captcha Discord asked for again, as linking's does.
    pub(super) fn open_join_captcha(&self) -> Vec<Effect> {
        match self
            .state
            .join
            .as_ref()
            .and_then(|join| join.captcha.clone())
        {
            Some(page) => vec![Effect::OpenPage(page)],
            None => vec![],
        }
    }

    pub(super) fn server_joined(
        &mut self,
        code: String,
        result: Result<JoinedServer, String>,
    ) -> Vec<Effect> {
        let Some(join) = self
            .state
            .join
            .as_mut()
            .filter(|join| join.joining && join.code.as_ref() == Some(&code))
        else {
            return vec![];
        };
        join.joining = false;
        join.captcha = None;
        let joined = match result {
            Ok(joined) => joined,
            Err(error) => {
                join.error = Some(error);
                return vec![];
            }
        };
        if joined.form {
            self.pending_onboarding = Some(joined.server.clone());
        }
        self.open_joined(&joined.server, joined.room)
    }

    /// Closes the dialog and opens the invite's channel, now or once it
    /// lists, or else its server.
    fn open_joined(&mut self, server: &str, room: String) -> Vec<Effect> {
        self.state.join = None;
        if self.state.rooms.iter().any(|listed| listed.id == room) {
            return self.dispatch(Action::Open(room));
        }
        if self.state.servers.iter().any(|listed| listed.id == server) {
            return self.dispatch(Action::Navigate(Navigation::Server(server.to_owned())));
        }
        self.pending_open = Some(room);
        vec![]
    }
}

/// The invite code in what someone typed, as Discord reads it.
fn typed_code(typed: &str) -> Option<String> {
    #[cfg(feature = "discord")]
    {
        yapfast_discord::invite::typed_code(typed).map(str::to_owned)
    }
    #[cfg(not(feature = "discord"))]
    {
        let _ = typed;
        None
    }
}
