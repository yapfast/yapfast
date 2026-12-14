//! Settings' Connected Apps: the accounts linked to the Discord account and
//! the apps it authorized, loaded as the page opens and again whenever
//! Discord says the links changed. See "Connected Apps" in
//! docs/discord/people.md.

use std::collections::HashSet;

use super::*;
use crate::chat::{AuthorizedApp, ConnectedApps, LinkedAccount};

/// What Connected Apps shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectedAppsPage {
    /// Whether the page was opened, so Discord's word that the links
    /// changed loads them again.
    pub opened: bool,
    pub loading: bool,
    /// Why the last load, or the last change, failed.
    pub error: Option<String>,
    pub accounts: Vec<LinkedAccount>,
    pub apps: Vec<AuthorizedApp>,
    /// Linked accounts (`kind/id`) and apps (their id) waiting on Discord.
    pub busy: HashSet<String>,
    /// The service whose sign-in page is being asked for.
    pub linking: Option<String>,
    /// The service whose sign-in page opened in the browser, until the
    /// account shows up.
    pub linked_in_browser: Option<String>,
    /// Discord's count of changes to the links the list was loaded after.
    pub(super) changes: u64,
}

/// A linked account's key in [`ConnectedAppsPage::busy`].
pub fn account_key(kind: &str, id: &str) -> String {
    format!("{kind}/{id}")
}

impl Application {
    /// Lists the linked accounts and authorized apps, as the page opens.
    pub(super) fn load_connected_apps(&mut self) -> Vec<Effect> {
        let page = &mut self.state.connected_apps;
        page.opened = true;
        if page.loading {
            return vec![];
        }
        page.loading = true;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::LoadConnectedApps,
        ))]
    }

    pub(super) fn connected_apps_loaded(&mut self, result: Result<ConnectedApps, String>) {
        let page = &mut self.state.connected_apps;
        page.loading = false;
        match result {
            Ok(loaded) => {
                if page
                    .linked_in_browser
                    .as_ref()
                    .is_some_and(|kind| loaded.accounts.iter().any(|account| &account.kind == kind))
                {
                    page.linked_in_browser = None;
                }
                page.accounts = loaded.accounts;
                page.apps = loaded.apps;
                page.error = None;
            }
            Err(error) => page.error = Some(error),
        }
    }

    /// Discord said the links changed: the open page lists them again.
    #[cfg(feature = "discord")]
    pub(super) fn connections_changed(&mut self, changes: u64) -> Vec<Effect> {
        let page = &mut self.state.connected_apps;
        if page.changes == changes {
            return vec![];
        }
        page.changes = changes;
        if !page.opened {
            return vec![];
        }
        self.load_connected_apps()
    }

    /// Shows a linked account on the profile or not, or what it does as
    /// the status; the switch moves at once, and back if Discord refuses.
    pub(super) fn set_linked_account(
        &mut self,
        kind: String,
        id: String,
        on_profile: Option<bool>,
        show_activity: Option<bool>,
    ) -> Vec<Effect> {
        let page = &mut self.state.connected_apps;
        let Some(account) = page
            .accounts
            .iter_mut()
            .find(|account| account.kind == kind && account.id == id)
        else {
            return vec![];
        };
        if let Some(on) = on_profile {
            account.on_profile = on;
        }
        if let Some(on) = show_activity {
            account.show_activity = on;
        }
        page.busy.insert(account_key(&kind, &id));
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SetLinkedAccount {
                kind,
                id,
                on_profile,
                show_activity,
            },
        ))]
    }

    pub(super) fn remove_linked_account(&mut self, kind: String, id: String) -> Vec<Effect> {
        let page = &mut self.state.connected_apps;
        if !page.busy.insert(account_key(&kind, &id)) {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::RemoveLinkedAccount { kind, id },
        ))]
    }

    pub(super) fn linked_account_changed(
        &mut self,
        kind: String,
        id: String,
        result: Result<Option<LinkedAccount>, String>,
    ) -> Vec<Effect> {
        let page = &mut self.state.connected_apps;
        page.busy.remove(&account_key(&kind, &id));
        let place = page
            .accounts
            .iter()
            .position(|account| account.kind == kind && account.id == id);
        match (result, place) {
            (Ok(Some(account)), Some(place)) => {
                page.accounts[place] = account;
                page.error = None;
            }
            (Ok(None), Some(place)) => {
                page.accounts.remove(place);
                page.error = None;
            }
            (Ok(_), None) => {}
            // What the switch showed is no longer so: list them again.
            (Err(error), _) => {
                page.error = Some(error);
                return self.load_connected_apps();
            }
        }
        vec![]
    }

    /// Asks where to sign in to the service `kind`, to open it in the
    /// browser, where Discord's site finishes the link.
    pub(super) fn link_account(&mut self, kind: String) -> Vec<Effect> {
        let page = &mut self.state.connected_apps;
        if page.linking.is_some() {
            return vec![];
        }
        page.linking = Some(kind.clone());
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::LinkAccount { kind },
        ))]
    }

    pub(super) fn link_account_at(
        &mut self,
        kind: String,
        result: Result<String, String>,
    ) -> Vec<Effect> {
        let page = &mut self.state.connected_apps;
        if page.linking.as_ref() != Some(&kind) {
            return vec![];
        }
        page.linking = None;
        match result {
            Ok(url) => {
                page.error = None;
                page.linked_in_browser = Some(kind);
                vec![Effect::OpenPage(url)]
            }
            Err(error) => {
                page.error = Some(error);
                vec![]
            }
        }
    }

    pub(super) fn deauthorize(&mut self, id: String) -> Vec<Effect> {
        if !self.state.connected_apps.busy.insert(id.clone()) {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::Deauthorize { id },
        ))]
    }

    pub(super) fn deauthorized(&mut self, id: String, result: Result<(), String>) {
        let page = &mut self.state.connected_apps;
        page.busy.remove(&id);
        match result {
            Ok(()) => {
                page.apps.retain(|app| app.id != id);
                page.error = None;
            }
            Err(error) => page.error = Some(error),
        }
    }
}
