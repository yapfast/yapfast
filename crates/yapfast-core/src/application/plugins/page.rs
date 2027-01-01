//! Settings → Plugins, from the application's side: what the page shows, and
//! what its requests do.
//!
//! The page reaches the runtime through [`crate::plugins::page::Source`], which
//! the interface's half (`src/ui/plugin_settings.rs`) implements over
//! [`Application::plugins_page`]; a request comes back here as an [`Action`], so
//! the runtime stays the only writer of a plugin's state.
//!
//! [`Application::plugins_page`] is a copy of what the runtime knows, taken when
//! the page draws itself: the page holds no lock and nothing is kept while it's
//! closed. With no plugin enabled there is no runtime either, and the page's one
//! question is whether plugins could run at all.

use crate::plugins::installing;
use crate::plugins::marketplace::{self, Catalog as Registry};
use crate::plugins::page::{
    self, Bulk, BulkRow, BulkState, Catalog, FetchError, Find, Helper, Progress, Request, Step,
};
use crate::plugins::spawn;
use std::sync::{Arc, Weak};
use yapfast_plugin_api::PluginId;
use yapfast_plugin_api::capability::{HostPattern, Permissions};

use super::super::{Action as AppAction, Application, Effect as AppEffect};
use super::Action as PluginAction;

/// What Settings → Plugins is in the middle of, which the runtime's view doesn't
/// hold: the fetch, its review, and the marketplace behind the catalog tab.
#[derive(Default)]
pub struct PageState {
    pub find: Find,
    /// What a review shows, kept until Install asks the store to write it.
    pub fetched: Option<installing::Fetched>,
    /// The marketplace tab's state, and the registry whose entries it lists.
    /// Both exist only while the page is open: `Request::Close` drops them, and
    /// the icons' bytes with them.
    pub catalog: Catalog,
    pub registry: Option<Arc<Registry>>,
    /// What each fetch the marketplace started is for, by the address it
    /// fetches, so its answer is checked against the entry that named it.
    /// They run side by side: browsing goes on while some are read.
    pub asks: std::collections::BTreeMap<String, Ask>,
    /// Where each marketplace install or update stands, by plugin id.
    pub progress: std::collections::BTreeMap<String, Progress>,
    /// Fetched plugins whose review waits for the one that is open: the
    /// review shows one at a time.
    pub ready: std::collections::VecDeque<Ready>,
    /// A marketplace plugin that asks for nothing risky installs without a
    /// review (Advanced's switch).
    pub skip_review: bool,
    /// A plugin installed from the marketplace or a URL turns on once it is
    /// written (Advanced's switch); an update never does.
    pub turn_on_installed: bool,
    /// The review that is open was said yes to, and is written by
    /// [`Request::Write`].
    pub confirmed: bool,
    /// The run of installs a selection asked for.
    pub bulk: Option<BulkRun>,
    /// Whether the registry was asked for since the page opened, so that
    /// showing the tab again doesn't fetch it twice.
    pub asked: bool,
    /// Whether the page that asked for the marketplace is open. A catalog
    /// that arrives after it closed is dropped rather than held: nothing of
    /// the marketplace outlives the page.
    pub open: bool,
    /// The plugins Update all has yet to update, in the order it goes: each
    /// starts when the one before was installed, and a plugin whose update
    /// needs the person's review, or fails, ends the rest.
    pub updating: Vec<String>,
    /// When the registry the page holds was read: an update goes by what the
    /// registry says now, not by a copy read when the page opened.
    pub read_at: Option<std::time::Instant>,
    /// The registry is being read again, on an update's or a return to the
    /// page, while the list goes on showing the copy it has.
    pub refreshing: bool,
    /// The updates pressed while it is read again, started when it lands.
    pub after_refresh: Vec<Then>,
    /// Bringing plugins over from another client.
    pub bring: BringState,
}

/// Bringing plugins over: what was read (only when the person asked), the
/// plugins still to bring, one at a time, and how each went. Dropped with
/// `Request::ForgetClients` and when the page closes.
#[derive(Default)]
pub struct BringState {
    reviewed: Weak<Registry>,
    pub view: page::BringView,
    pub queue: std::collections::VecDeque<page::BringItem>,
    pub current: Option<page::BringItem>,
    pub total: usize,
    pub done: Vec<page::Brought>,
    pub powerful: bool,
}

/// An update waiting on a fresh read of the registry.
pub enum Then {
    One(String),
    All,
    Many(Vec<String>),
}

/// A registry copy older than this is read again before an update goes by it.
const CATALOG_FRESH: std::time::Duration = marketplace::FRESH_FOR;
/// A page the person comes back to reads the registry again past this age.
const CATALOG_REVISIT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// A fetched plugin and the review it waits to show.
pub struct Ready {
    fetched: installing::Fetched,
    review: page::Review,
}

/// A selection's installs: what is left to start, and how each row stands.
pub struct BulkRun {
    reviewed: Weak<Registry>,
    pub rows: Vec<BulkRow>,
    pub queue: std::collections::VecDeque<String>,
    pub turn_on: bool,
}

impl BulkRun {
    fn state(&mut self, id: &str, state: BulkState) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.id == id) {
            row.state = state;
        }
    }
}

/// Whether a selection's row has its answer.
fn bulk_done(state: &BulkState) -> bool {
    matches!(
        state,
        BulkState::Installed | BulkState::Skipped(_) | BulkState::Failed(_)
    )
}

impl PageState {
    // Bind a whole selection to the catalog the person saw without keeping
    // listings or icons alive when the page closes.
    fn reviewed_catalog(&self) -> Weak<Registry> {
        self.registry
            .as_ref()
            .map(Arc::downgrade)
            .unwrap_or_default()
    }

    fn reviewed_entry(&self, ask: &Ask) -> Result<(&Registry, &marketplace::Entry), String> {
        let registry = self
            .registry
            .as_ref()
            .ok_or("the marketplace was closed before it was read")?;
        let selection = match ask {
            Ask::Bulk { .. } => {
                let run = self.bulk.as_ref().ok_or("the selection was closed")?;
                Some(&run.reviewed)
            }
            Ask::Bring { .. } => Some(&self.bring.reviewed),
            _ => None,
        };
        if selection.is_some_and(|seen| !seen.ptr_eq(&Arc::downgrade(registry))) {
            return Err("the marketplace changed, review the selection again".into());
        }
        let entry = registry
            .entry(ask.id())
            .ok_or("the marketplace doesn't list it")?;
        Ok((registry, entry))
    }

    fn check_selection<'a>(
        &self,
        ask: &Ask,
        entry: &marketplace::Entry,
        blocks: bool,
        capabilities: &[String],
        mut network: impl Iterator<Item = &'a String>,
    ) -> Result<(), String> {
        if blocks
            || capabilities
                .iter()
                .any(|cap| !entry.capabilities.contains(cap))
            || network.any(|host| !entry.network.contains(host))
        {
            return Err(format!(
                "{} asks for more than the marketplace lists for it, so it was skipped",
                entry.name
            ));
        }
        if matches!(ask, Ask::Bring { .. })
            && !self.bring.powerful
            && page::has_powerful(capabilities)
        {
            return Err("it asks for a powerful permission, and the box saying you understand wasn't ticked".into());
        }
        Ok(())
    }

    fn verified_review(
        &self,
        ask: &Ask,
        fetched: &installing::Fetched,
    ) -> Result<(page::Review, Permissions), String> {
        let id = ask.id();
        if fetched.id.as_str() != id {
            return Err(format!("Expected {id}, received {}", fetched.id));
        }
        let (mut review, permissions) = fetched.review_and_permissions();
        let permissions = permissions.ok_or("the plugin manifest could not be read")?;
        // A URL install updates from its own source, even if a listing shares its id.
        if matches!(ask, Ask::Update { listed: false, .. }) {
            return Ok((review, permissions));
        }
        let (registry, entry) = self.reviewed_entry(ask)?;
        registry.verify(entry, fetched)?;
        if matches!(ask, Ask::Bulk { .. } | Ask::Bring { .. }) {
            self.check_selection(
                ask,
                entry,
                review.blocks,
                &review.capabilities,
                review.network.iter(),
            )?;
        } else {
            review.reviewed = true;
            review.icon = entry.icon.as_ref().map(|_| marketplace::icon_url(id));
            if review.authors.is_empty() {
                review.authors.clone_from(&entry.authors);
            }
            if ask.is_update() {
                review.changes.clone_from(&entry.changes);
            }
        }
        Ok((review, permissions))
    }

    /// Sets the rows of a selection's run as they are, for the window's tests
    /// to draw each state a run passes through without fetching anything.
    #[doc(hidden)]
    pub fn show_bulk_rows(&mut self, rows: Vec<BulkRow>, turn_on: bool) {
        self.bulk = Some(BulkRun {
            reviewed: Weak::new(),
            rows,
            queue: std::collections::VecDeque::new(),
            turn_on,
        });
    }
}

/// What a fetch the page started is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Install {
        id: String,
    },
    /// Install from the plugin's own page, which listed what it can do: the
    /// access that page showed, from the entry as it was then.
    InstallRead {
        id: String,
        capabilities: Vec<String>,
        network: Vec<String>,
    },
    Update {
        id: String,
        /// It fetches the marketplace entry's pin, and is checked against
        /// that entry. Otherwise it fetches the install's own source (a URL
        /// install, which an entry sharing its id doesn't take over), which
        /// no entry vouches for or refuses.
        listed: bool,
    },
    /// One of a selection's: no review of its own, the selection's was read.
    Bulk {
        id: String,
    },
    /// One plugin of those being brought over from another client.
    Bring {
        id: String,
    },
}

impl Ask {
    fn id(&self) -> &str {
        match self {
            Ask::Install { id }
            | Ask::InstallRead { id, .. }
            | Ask::Update { id, .. }
            | Ask::Bulk { id }
            | Ask::Bring { id } => id,
        }
    }

    fn is_update(&self) -> bool {
        matches!(self, Ask::Update { .. })
    }

    /// Whether the page the person pressed Install on said everything
    /// `review` does: no access past what it listed, none marked in red, and
    /// nothing only a review says (what it needs, more memory than usual,
    /// holding a message back when it fails).
    fn said(&self, review: &page::Review) -> bool {
        let Ask::InstallRead {
            capabilities,
            network,
            ..
        } = self
        else {
            return false;
        };
        review
            .capabilities
            .iter()
            .all(|cap| capabilities.contains(cap))
            && review.network.iter().all(|host| network.contains(host))
            && !page::danger(&review.capabilities)
            && review.powerful.is_empty()
            && !review.blocks
            && review.memory_pages <= page::DEFAULT_PAGES
            && review.dependencies.iter().all(|needed| needed.installed)
    }
}

impl Application {
    /// What Settings → Plugins shows: a row per installed plugin, what each is
    /// doing, and what the helper is doing.
    pub fn plugins_page(&self) -> page::View {
        let mut view = match self.state.plugins.as_deref() {
            Some(plugins) => plugins.page(),
            None => page::View {
                helper: if spawn::program().is_ok() {
                    Helper::Stopped
                } else {
                    Helper::Missing
                },
                ..page::View::default()
            },
        };
        // The fetch and its review are the page's own: the runtime's view can't
        // hold a plugin that isn't installed yet.
        view.find = self.plugin_page.find.clone();
        view.progress = self.plugin_page.progress.clone();
        view.bulk = self.plugin_page.bulk.as_ref().map(|run| Bulk {
            rows: run.rows.clone(),
            turn_on: run.turn_on,
        });
        view.catalog = self.plugin_page.catalog.clone();
        view.bring = self.plugin_page.bring.view.clone();
        // What the registry lists is what makes a plugin's origin The
        // marketplace, and what says whether a newer commit is listed. It is
        // read here rather than kept in the row, so a page with no catalog
        // says nothing about a marketplace it hasn't read.
        if let Some(registry) = &self.plugin_page.registry {
            registry.describe(&mut view.installed);
        }
        // What "Turn them back on" would restore is safe mode's, not the
        // runtime's: it outlives the plugins being off.
        view.all_off = self.plugins_all_off();
        // The routes a plugin's page lists name their channel or server.
        for plugin in &mut view.installed {
            for route in &mut plugin.rates {
                route.route = self.route_words(&route.route);
            }
        }
        view
    }

    /// Carries out what the page asked for, and hands back what the interface
    /// has to do about it.
    ///
    /// An install, a removal, a switch or a folder loaded changes which
    /// plugins are on, so what the window draws for them is checked here too,
    /// with the click, rather than only when the statuses arrive.
    pub fn plugins_page_request(&mut self, request: Request) -> Vec<AppEffect> {
        let mut effects = self.plugins_page_answer(request);
        self.watch_gateway(self.plugins_on());
        effects.extend(self.plugins_interface_moved());
        effects
    }

    fn plugins_page_answer(&mut self, request: Request) -> Vec<AppEffect> {
        match request {
            Request::SetEnabled { plugin, enabled } => match PluginId::parse(&plugin) {
                // The state it settles in comes back as `Effect::Plugin` with a
                // status, which redraws the row: nothing is guessed here.
                Ok(plugin) => self.dispatch(AppAction::Plugin(PluginAction::SetEnabled {
                    plugin,
                    enabled,
                })),
                Err(error) => {
                    tracing::warn!(%error, %plugin, "the plugin page asked about a name that isn't a plugin id");
                    Vec::new()
                }
            },
            Request::Restart { plugin } => self.plugins_restart(&plugin),
            // The page is open or closed. The view is a copy taken when it
            // draws, so nothing is held or sampled in between either way; the
            // marketplace is the one thing that is: it is read while the page
            // is open and dropped when it closes.
            Request::Open => self.plugins_catalog_open(),
            Request::Close => self.plugins_catalog_close(),
            Request::LoadCatalog => self.plugins_catalog_ask(true),
            Request::Install { plugin } => self.plugins_install_listed(&plugin, false),
            Request::InstallRead { plugin } => self.plugins_install_listed(&plugin, true),
            Request::Update { plugin } => self.plugins_update_fresh(Then::One(plugin)),
            Request::UpdateAll => self.plugins_update_fresh(Then::All),
            Request::UpdateMany { plugins } => self.plugins_update_fresh(Then::Many(plugins)),
            Request::InstallMany { plugins, turn_on } => self.plugins_bulk_start(&plugins, turn_on),
            Request::EndBulk => self.plugins_bulk_end(),
            Request::SkipReview(skip) => {
                self.plugin_page.skip_review = skip;
                Vec::new()
            }
            Request::TurnOnInstalled(on) => {
                self.plugin_page.turn_on_installed = on;
                Vec::new()
            }
            Request::Find { url } => {
                self.plugins_find(url, None);
                vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
            }
            Request::Confirm => {
                // Nothing to install: the page's Install button without a review
                // behind it, which asks for nothing rather than redrawing.
                if self.plugin_page.fetched.is_none() || self.plugin_page.confirmed {
                    return Vec::new();
                }
                // Said yes: the row says it is installing now, and the write
                // follows as `Request::Write`, once that has been drawn.
                if let Find::Review(review) = &self.plugin_page.find {
                    let name = review.name.clone();
                    if let Some(progress) = self.plugin_page.progress.get_mut(&review.id) {
                        *progress = Progress::Installing;
                    }
                    self.plugin_page.find = Find::Installing { name };
                }
                self.plugin_page.confirmed = true;
                vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
            }
            Request::Write => {
                if !std::mem::take(&mut self.plugin_page.confirmed) {
                    return Vec::new();
                }
                let mut effects = self.plugins_install();
                self.plugins_promote_review();
                effects.push(AppEffect::Plugin(crate::application::plugins::Effect::Page));
                effects
            }
            Request::Cancel => {
                self.plugin_page.updating.clear();
                if let Find::Review(review) = &self.plugin_page.find {
                    self.plugin_page.progress.remove(&review.id);
                }
                self.plugin_page.find = Find::Idle;
                self.plugin_page.fetched = None;
                self.plugin_page.confirmed = false;
                self.plugins_promote_review();
                vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
            }
            Request::Uninstall {
                plugin,
                delete_data,
            } => self.plugins_remove(&plugin, delete_data),
            Request::RollBack { plugin } => self.plugins_roll_back(&plugin),
            Request::InstallScript(path) => self.plugins_install_script(&path),
            // Taking something back from a plugin's page takes effect on its
            // next request, not on the next start: the gate asks every time.
            Request::Revoke { plugin, permission } => self.plugins_revoke(&plugin, &permission),
            // The development loop: a folder that reloads as its files change.
            Request::LoadFolder(path) => self.plugins_load_folder(&path),
            // A setting changed: the runtime applies it, writes it down and tells
            // a running instance, so it takes effect with no restart. The page
            // draws itself again either way, because a value the form refused
            // says why under its field.
            Request::Setting { plugin, edit } => {
                self.plugins_set_setting(&plugin, edit);
                let mut effects =
                    vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)];
                // Menu rows that follow its settings are built again.
                if self.plugin_menus_follow_settings(&plugin) {
                    effects.push(AppEffect::Plugin(
                        crate::application::plugins::Effect::Interface,
                    ));
                }
                effects
            }
            // The person used a widget a widget setting draws. It holds no value
            // to store; the plugin hears about it the way it hears about a
            // change, and draws its answer itself.
            Request::SettingWidget {
                plugin,
                key,
                id,
                value,
            } => {
                self.plugins_setting_widget(&plugin, &key, &id, &value);
                Vec::new()
            }
            Request::EditHook(edit) => {
                if let Some(plugins) = self.state.plugins.as_mut()
                    && let Err(error) = plugins.edit_hook(edit)
                {
                    self.state.notice = Some(crate::application::Notice::Error(format!(
                        "Couldn't change hook order. {error:#}"
                    )));
                }
                vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
            }
            // Advanced's two pickers. Each changes one number of the pair the
            // runtime holds, and the page draws itself again so it shows the
            // pair in force.
            Request::SetMemoryBudget(mib) => {
                self.plugins_set_limits(|limits| yapfast_plugin_api::limits::Limits {
                    memory_mib: mib,
                    ..limits
                })
            }
            Request::TurnAllOff => self.plugins_turn_all_off(),
            Request::TurnBackOn => self.plugins_turn_back_on(),
            Request::SetIdleMinutes(minutes) => {
                self.plugins_set_limits(|limits| yapfast_plugin_api::limits::Limits {
                    idle_minutes: minutes,
                    ..limits
                })
            }
            Request::LookForClients => {
                let found = crate::plugins::bring::look(&crate::plugins::bring::Env::current());
                self.plugin_page.bring.view.problem = None;
                self.plugin_page.bring.view.found = Some(Arc::from(found));
                vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
            }
            Request::ReadClientFolder(path) => {
                let bring = &mut self.plugin_page.bring.view;
                match crate::plugins::bring::read_chosen(&path) {
                    Ok(found) => {
                        bring.problem = None;
                        bring.found = Some(Arc::from(vec![found]));
                    }
                    Err(problem) => {
                        bring.found = None;
                        bring.problem = Some(format!("{}: {problem}.", path.display()));
                    }
                }
                vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
            }
            Request::Bring { items, powerful } => self.plugins_bring(items, powerful),
            Request::ForgetClients => {
                self.plugin_page.bring = BringState::default();
                vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
            }
        }
    }

    /// Starts bringing the ticked plugins over: one at a time, each fetched
    /// at the commit its listing pins and checked against it, as an install
    /// from the marketplace is. The ticked list was the review.
    fn plugins_bring(&mut self, items: Vec<page::BringItem>, powerful: bool) -> Vec<AppEffect> {
        let reviewed = self.plugin_page.reviewed_catalog();
        let bring = &mut self.plugin_page.bring;
        if bring.current.is_some() || !bring.queue.is_empty() {
            return Vec::new();
        }
        bring.reviewed = reviewed;
        bring.total = items.len();
        bring.queue = items.into();
        bring.done.clear();
        bring.powerful = powerful;
        let mut effects = self.plugins_bring_next();
        effects.push(AppEffect::Plugin(crate::application::plugins::Effect::Page));
        effects
    }

    /// Takes the next plugin to bring, and fetches it, or finishes at once
    /// when it is installed already. With none left, the summary shows.
    fn plugins_bring_next(&mut self) -> Vec<AppEffect> {
        let mut effects = Vec::new();
        loop {
            let Some(item) = self.plugin_page.bring.queue.pop_front() else {
                let bring = &mut self.plugin_page.bring;
                bring.current = None;
                bring.view.run = page::BringRun::Done(Arc::from(std::mem::take(&mut bring.done)));
                return effects;
            };
            let bring = &mut self.plugin_page.bring;
            bring.view.run = page::BringRun::Working {
                done: bring.total - bring.queue.len() - 1,
                total: bring.total,
                name: item.name.clone(),
            };
            let ask = Ask::Bring {
                id: item.id.clone(),
            };
            let entry = match self.plugin_page.reviewed_entry(&ask) {
                Ok((_, entry)) => entry,
                Err(why) => {
                    self.plugins_bring_failed(item, why);
                    continue;
                }
            };
            if let Some(installed) = self.plugins_page().plugin(&item.id) {
                let matches = entry.tracks(installed)
                    && installed.commit.eq_ignore_ascii_case(&entry.rev)
                    && PluginId::parse(&item.id).is_ok_and(|id| {
                        self.state
                            .plugins
                            .as_ref()
                            .is_some_and(|plugins| plugins.matches_module(&id, &entry.sha256))
                    });
                if !matches {
                    self.plugins_bring_failed(
                        item,
                        "The installed copy differs from the marketplace listing. Review it separately before turning it on.".into(),
                    );
                } else if let Err(why) = self.plugin_page.check_selection(
                    &ask,
                    entry,
                    installed.blocks,
                    &installed.capabilities,
                    installed
                        .grants
                        .iter()
                        .filter(|grant| grant.declared)
                        .map(|grant| &grant.host),
                ) {
                    self.plugins_bring_failed(item, why);
                } else {
                    effects.extend(self.plugins_bring_finish(item, true));
                }
                continue;
            }
            if self.state.plugins.is_none() {
                let why = self.plugins_unavailable("it can't be installed");
                self.plugins_bring_failed(item, why);
                continue;
            }
            let url = entry.url();
            self.plugin_page.asks.insert(url.clone(), ask);
            self.plugin_page.bring.current = Some(item);
            if let Some(plugins) = self.state.plugins.as_mut() {
                plugins.fetch(url);
            }
            return effects;
        }
    }

    fn plugins_bring_failed(&mut self, item: page::BringItem, why: String) {
        self.plugin_page.bring.done.push(page::Brought {
            id: item.id,
            name: item.name,
            theirs: item.theirs,
            result: Err(why),
            already: false,
            applied: Vec::new(),
            refused: Vec::new(),
            unknown: item.unknown,
        });
    }

    /// A plugin being brought was fetched, or wasn't: it is checked against
    /// its listing and installed, then turned on and set up, and the next
    /// one is fetched.
    fn plugins_bring_fetched(
        &mut self,
        ask: &Ask,
        result: Result<installing::Fetched, String>,
    ) -> Vec<AppEffect> {
        let Some(item) = self
            .plugin_page
            .bring
            .current
            .take_if(|item| item.id == ask.id())
        else {
            return Vec::new();
        };
        let mut effects = Vec::new();
        let outcome = result.and_then(|fetched| {
            self.plugin_page.verified_review(ask, &fetched)?;
            let plugins = self
                .state
                .plugins
                .as_mut()
                .ok_or_else(|| "the plugin system isn't running".to_owned())?;
            plugins
                .install(&fetched.into_package())
                .map_err(|error| format!("{error:#}"))
        });
        match outcome {
            Ok(()) => effects.extend(self.plugins_bring_finish(item, false)),
            Err(why) => self.plugins_bring_failed(item, why),
        }
        effects.extend(self.plugins_bring_next());
        effects
    }

    /// An installed plugin being brought: turned on, and given the settings
    /// its map made of theirs, each checked by the setting's own rules. A
    /// number past a setting's range is brought to its nearest end.
    fn plugins_bring_finish(&mut self, item: page::BringItem, already: bool) -> Vec<AppEffect> {
        let Ok(id) = PluginId::parse(&item.id) else {
            self.plugins_bring_failed(item, "its id isn't a plugin id".into());
            return Vec::new();
        };
        let (applied, refused) = match self.state.plugins.as_mut() {
            Some(plugins) => plugins.bring_settings(&id, &item.settings),
            None => (Vec::new(), Vec::new()),
        };
        let effects = self.dispatch(AppAction::Plugin(PluginAction::SetEnabled {
            plugin: id,
            enabled: true,
        }));
        self.plugin_page.bring.done.push(page::Brought {
            id: item.id,
            name: item.name,
            theirs: item.theirs,
            result: Ok(()),
            already,
            applied,
            refused,
            unknown: item.unknown,
        });
        effects
    }

    /// What one Advanced picker asks for: the pair in force with one number
    /// changed, kept in `budget.json` and sent to a helper that is running.
    ///
    /// The choice applies now even when it couldn't be written down, so a save
    /// that failed is a notice and not a refusal. With no plugin runtime there
    /// is nothing to keep and nothing to tell: the picker moves and changes
    /// nothing, and the page keeps showing the defaults.
    fn plugins_set_limits(
        &mut self,
        change: impl FnOnce(yapfast_plugin_api::limits::Limits) -> yapfast_plugin_api::limits::Limits,
    ) -> Vec<AppEffect> {
        let Some(plugins) = self.state.plugins.as_mut() else {
            return Vec::new();
        };
        let chosen = change(plugins.limits());
        if let Err(error) = plugins.set_limits(chosen) {
            self.state.notice = Some(crate::application::Notice::Error(format!(
                "These limits apply now, but couldn't be saved: {error:#}"
            )));
        }
        vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
    }
    /// Takes back one of a plugin's permissions, from its page.
    ///
    /// A host is the one the gate holds: taking it back refuses the plugin's
    /// next request for it, and refuses the requests already waiting about it.
    /// A capability is the manifest's, which the page only reads.
    fn plugins_revoke(&mut self, plugin: &str, permission: &page::Permission) -> Vec<AppEffect> {
        let host = match permission {
            page::Permission::Host(host) => host,
            // A powerful capability is the person's to take back: one click,
            // and its next use asks again. Any other is the manifest's own.
            page::Permission::Capability(name) => {
                let capability = serde_json::from_value::<yapfast_plugin_api::capability::Capability>(
                    serde_json::Value::String(name.clone()),
                );
                let (Ok(id), Ok(capability)) = (PluginId::parse(plugin), capability) else {
                    return Vec::new();
                };
                if !capability.asks_first() {
                    tracing::debug!(
                        %plugin,
                        "a capability is declared by the manifest, so there is nothing to take back"
                    );
                    return Vec::new();
                }
                if let Some(plugins) = self.state.plugins.as_mut()
                    && let Err(error) = plugins.revoke_powerful(&id, capability)
                {
                    self.state.notice = Some(crate::application::Notice::Error(format!(
                        "Couldn't take {name} back: {error:#}"
                    )));
                }
                return vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)];
            }
        };
        let (Ok(id), Ok(pattern)) = (PluginId::parse(plugin), HostPattern::parse(host)) else {
            self.state.notice = Some(crate::application::Notice::Error(format!(
                "Couldn't take {host} back from {plugin}"
            )));
            return Vec::new();
        };
        if let Some(plugins) = self.state.plugins.as_ref()
            && let Err(error) = plugins.revoke_host(&id, &pattern)
        {
            self.state.notice = Some(crate::application::Notice::Error(format!(
                "Couldn't take {host} back: {error:#}"
            )));
            return Vec::new();
        }
        // A question about the host that was just taken back has its answer:
        // nobody is going to allow what was taken away.
        let asked = self
            .state
            .plugin_consent
            .as_ref()
            .is_some_and(|ask| ask.plugin == id && ask.host == *host);
        let mut effects = if asked {
            self.close_consent()
        } else {
            Vec::new()
        };
        effects.push(AppEffect::Plugin(crate::application::plugins::Effect::Page));
        effects
    }

    /// Applies one setting's change, which the runtime makes true at once: the
    /// value is checked as the form declares it, stored, and handed to the
    /// running instance.
    /// Whether a plugin's menu rows follow one of its settings.
    pub(in crate::application) fn plugin_menus_follow_settings(&self, plugin: &str) -> bool {
        self.state.plugins.as_ref().is_some_and(|plugins| {
            plugins
                .interfaces()
                .iter()
                .any(|manifest| manifest.id == plugin && manifest.menus_follow_settings())
        })
    }

    /// A plugin's settings, for the window to test its manifest's menu rows
    /// against.
    pub fn plugin_setting_values(&self, plugin: &str) -> Option<serde_json::Value> {
        let plugin = PluginId::parse(plugin).ok()?;
        self.state.plugins.as_ref()?.setting_values(&plugin)
    }

    fn plugins_set_setting(&mut self, plugin: &str, edit: crate::plugins::settings::Edit) {
        let Ok(plugin) = PluginId::parse(plugin) else {
            tracing::warn!(%plugin, "a setting changed for a name that isn't a plugin id");
            return;
        };
        if let Some(plugins) = self.state.plugins.as_mut() {
            plugins.set_setting(&plugin, edit);
        }
    }

    /// Hands a widget's input to the plugin that drew it.
    fn plugins_setting_widget(&mut self, plugin: &str, key: &str, id: &str, value: &str) {
        let Ok(plugin) = PluginId::parse(plugin) else {
            tracing::warn!(%plugin, "a widget answered for a name that isn't a plugin id");
            return;
        };
        if let Some(plugins) = self.state.plugins.as_mut() {
            plugins.setting_widget(&plugin, key, id, value);
        }
    }

    /// Asks the runtime to read a plugin out of its repository. The answer
    /// arrives as a notice on the application's own event path, so the window
    /// never waits on a fetch.
    ///
    /// One the marketplace asked for (`ask`) runs beside the others and keeps
    /// to its own row's progress; Add from URL (none) is the page's one fetch,
    /// and shows in the page.
    fn plugins_find(&mut self, url: String, ask: Option<Ask>) {
        let Some(ask) = ask else {
            self.plugin_page.fetched = None;
            let Some(plugins) = self.state.plugins.as_mut() else {
                self.plugin_page.find = Find::Failed {
                    url,
                    error: FetchError::Unavailable(
                        self.plugins_unavailable("no repository can be read"),
                    ),
                };
                return;
            };
            self.plugin_page.find = Find::Fetching {
                url: url.clone(),
                step: Step::Fetching,
            };
            plugins.fetch(url);
            return;
        };
        let id = ask.id().to_owned();
        // Pressed twice, or while it is already on its way.
        if matches!(
            self.plugin_page.progress.get(&id),
            Some(Progress::Fetching | Progress::Waiting | Progress::Installing)
        ) {
            return;
        }
        if self.state.plugins.is_none() {
            let why = self.plugins_unavailable("no repository can be read");
            self.plugin_page.progress.insert(id, Progress::Failed(why));
            return;
        }
        self.plugin_page.progress.insert(id, Progress::Fetching);
        self.plugin_page.asks.insert(url.clone(), ask);
        if let Some(plugins) = self.state.plugins.as_mut() {
            plugins.fetch(url);
        }
    }

    /// A fetch the marketplace asked for failed: its row says why, and the
    /// page shows the reason where the person is looking. A selection's goes
    /// on to its next plugin and keeps the reason for its summary.
    fn plugins_fetch_failed(&mut self, ask: Option<&Ask>, url: String, error: FetchError) {
        self.plugin_page.updating.clear();
        let Some(ask) = ask else {
            self.plugin_page.find = Find::Failed { url, error };
            self.plugin_page.fetched = None;
            return;
        };
        let id = ask.id().to_owned();
        let why = error.text();
        self.plugin_page
            .progress
            .insert(id.clone(), Progress::Failed(why.clone()));
        // A selection's reason is in its summary, and a single install's on
        // its row: the page itself has nothing new in it, where the person
        // may be scrolled to somewhere else.
        if let Some(run) = self.plugin_page.bulk.as_mut() {
            run.state(&id, BulkState::Failed(why));
        }
    }

    /// What a fetch found, or why it found nothing: the notice's answer.
    pub(in crate::application) fn plugins_fetched(
        &mut self,
        url: String,
        result: Result<installing::Fetched, String>,
    ) -> Vec<AppEffect> {
        let ask = self.plugin_page.asks.remove(&url);
        if let Some(ask @ Ask::Bring { .. }) = &ask {
            return self.plugins_bring_fetched(ask, result);
        }
        let mut effects = Vec::new();
        match result {
            Ok(fetched) => {
                let Some(ask) = ask else {
                    // Add from URL: nothing reviewed it, and the dialog says so.
                    if matches!(self.plugin_page.find, Find::Fetching { .. }) {
                        self.plugin_page.find = Find::Idle;
                    }
                    let review = fetched.review();
                    self.plugins_review_ready(fetched, review);
                    return effects;
                };
                self.plugins_marketplace_fetched(ask, url, fetched, &mut effects);
            }
            Err(error) => {
                self.plugins_fetch_failed(ask.as_ref(), url, FetchError::Unreachable(error));
            }
        }
        // A selection's next plugin starts once this one has an answer.
        if self.plugin_page.bulk.is_some() {
            self.plugins_bulk_next();
        }
        effects
    }

    /// A marketplace plugin was read: it is checked against the entry that
    /// named it, and then installed or put up for review.
    fn plugins_marketplace_fetched(
        &mut self,
        ask: Ask,
        url: String,
        fetched: installing::Fetched,
        effects: &mut Vec<AppEffect>,
    ) {
        let id = ask.id().to_owned();
        let (mut review, permissions) = match self.plugin_page.verified_review(&ask, &fetched) {
            Ok(review) => review,
            Err(error) => {
                self.plugins_fetch_failed(Some(&ask), url, FetchError::Mismatch(error));
                return;
            }
        };
        if matches!(ask, Ask::Bulk { .. }) {
            self.plugins_install_fetched(fetched, &id, effects);
            return;
        }
        let installed = self
            .plugins_page()
            .installed
            .into_iter()
            .find(|installed| installed.id == id);
        if let Some(installed) = &installed {
            review.replaces = Some(installed.version.clone());
            let adds_access = self
                .state
                .plugins
                .as_ref()
                .is_none_or(|plugins| plugins.expands_access(&fetched.id, &permissions));
            // A host is reach as much as a capability is: a new one in
            // the manifest would be granted by the one click, and with
            // `messages.read` it is where messages could go. So is more
            // memory than the person agreed to.
            let adds_host = review.network.iter().any(|host| {
                !installed
                    .grants
                    .iter()
                    .any(|grant| &grant.host == host && (grant.declared || grant.allowed))
            });
            let adds_memory = review.memory_pages > installed.memory_pages;
            let adds =
                adds_access || adds_host || adds_memory || (review.blocks && !installed.blocks);
            // An update that asks for nothing the person hasn't already
            // given is one click (`docs/plugins/host.md`); one that
            // does shows its review first.
            if ask.is_update() && !adds {
                self.plugin_page
                    .progress
                    .insert(id.clone(), Progress::Installing);
                let installed_now = self.plugins_install_fetched(fetched, &id, effects);
                // Update all goes on to the next, if this one went in.
                if installed_now {
                    self.plugins_update_next();
                } else {
                    self.plugin_page.updating.clear();
                }
                return;
            }
        }
        // Its own page said all of it beside the button, or it asks for
        // nothing risky and Options' switch says to skip the review: it goes
        // in on the click. An update never does (what it adds is for the
        // person to see), and a repository's own address isn't reviewed by
        // anyone.
        let skipped = self.plugin_page.skip_review
            && matches!(ask, Ask::Install { .. } | Ask::InstallRead { .. })
            && !review.risky();
        if installed.is_none() && (skipped || ask.said(&review)) {
            self.plugins_install_fetched(fetched, &id, effects);
            return;
        }
        self.stop_updating_all(&review.name);
        self.plugin_page.progress.insert(id, Progress::Waiting);
        self.plugins_review_ready(fetched, review);
    }

    /// Puts a fetched plugin's review up, or behind the one that is open.
    fn plugins_review_ready(&mut self, fetched: installing::Fetched, review: page::Review) {
        self.plugin_page.ready.push_back(Ready { fetched, review });
        self.plugins_promote_review();
    }

    /// Opens the next waiting review when none is open.
    fn plugins_promote_review(&mut self) {
        if !matches!(self.plugin_page.find, Find::Idle | Find::Failed { .. }) {
            return;
        }
        if let Some(next) = self.plugin_page.ready.pop_front() {
            self.plugin_page.find = Find::Review(Box::new(next.review));
            self.plugin_page.fetched = Some(next.fetched);
        }
    }

    /// Writes a fetched plugin without a review of its own, and says how the
    /// row's install went. Whether it went in.
    fn plugins_install_fetched(
        &mut self,
        fetched: installing::Fetched,
        id: &str,
        effects: &mut Vec<AppEffect>,
    ) -> bool {
        self.plugin_page
            .progress
            .insert(id.to_owned(), Progress::Installing);
        if let Some(run) = self.plugin_page.bulk.as_mut() {
            run.state(id, BulkState::Installing);
        }
        // A plugin new to this computer, as an update replaces one already here.
        let new_here = !self
            .plugins_page()
            .installed
            .iter()
            .any(|installed| installed.id == id);
        let Some(plugins) = self.state.plugins.as_mut() else {
            let why = self.plugins_unavailable("it can't be installed");
            self.plugin_page
                .progress
                .insert(id.to_owned(), Progress::Failed(why.clone()));
            if let Some(run) = self.plugin_page.bulk.as_mut() {
                run.state(id, BulkState::Failed(why));
            }
            return false;
        };
        match plugins.install(&fetched.into_package()) {
            Ok(()) => {
                self.plugin_page
                    .progress
                    .insert(id.to_owned(), Progress::Installed);
                let turn_on = match self.plugin_page.bulk.as_mut() {
                    Some(run) if run.rows.iter().any(|row| row.id == id) => {
                        run.state(id, BulkState::Installed);
                        run.turn_on
                    }
                    _ => self.plugin_page.turn_on_installed && new_here,
                };
                if turn_on && let Ok(plugin) = PluginId::parse(id) {
                    effects.extend(self.dispatch(AppAction::Plugin(PluginAction::SetEnabled {
                        plugin,
                        enabled: true,
                    })));
                }
                self.watch_gateway(self.plugins_on());
                effects.extend(self.plugins_interface_moved());
                true
            }
            Err(error) => {
                let why = format!("{error:#}");
                self.plugin_page
                    .progress
                    .insert(id.to_owned(), Progress::Failed(why.clone()));
                if let Some(run) = self.plugin_page.bulk.as_mut() {
                    run.state(id, BulkState::Failed(why));
                }
                false
            }
        }
    }

    /// Update all: starts the plugins that have an update and ask for nothing
    /// new (their capabilities, as the row says, and the review of one that
    /// turns out to ask for a host or memory shows when its turn comes).
    fn plugins_update_all(&mut self) -> Vec<AppEffect> {
        self.plugins_update_these(None)
    }

    /// Update all, or those of `only`.
    fn plugins_update_these(&mut self, only: Option<&[String]>) -> Vec<AppEffect> {
        self.plugin_page.updating = self
            .plugins_page()
            .installed
            .into_iter()
            .filter(|installed| only.is_none_or(|only| only.contains(&installed.id)))
            .filter(|installed| {
                installed
                    .update
                    .as_ref()
                    .is_some_and(|update| update.adds.is_empty())
            })
            .map(|installed| installed.id)
            .collect();
        self.plugin_page.updating.reverse();
        self.plugins_update_next();
        vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
    }

    /// Starts the next plugin Update all has, if any.
    fn plugins_update_next(&mut self) {
        while let Some(next) = self.plugin_page.updating.pop() {
            let _ = self.plugins_update(&next);
            // A plugin that couldn't start (nothing to update from) is
            // passed over; one that did is on its way.
            if matches!(
                self.plugin_page.progress.get(&next),
                Some(Progress::Fetching)
            ) {
                return;
            }
        }
    }

    /// An update that needs the person's review ends Update all: what is left
    /// of it is theirs to update from the rows, and it says so.
    fn stop_updating_all(&mut self, name: &str) {
        let left = std::mem::take(&mut self.plugin_page.updating);
        if left.is_empty() {
            return;
        }
        self.state.notice = Some(crate::application::Notice::Error(format!(
            "{name} asks for more than it had, so Update all stopped there. {} more can be \
             updated from their rows.",
            left.len()
        )));
    }

    /// The marketplace was read, or it couldn't be: its listings take the
    /// place of the tab's spinner, and a plugin the registry took down for a
    /// security reason is said where the person is looking.
    pub(in crate::application) fn plugins_catalog_read(
        &mut self,
        result: Result<Box<Registry>, String>,
    ) -> Vec<AppEffect> {
        let refreshed = std::mem::take(&mut self.plugin_page.refreshing);
        let waiting = std::mem::take(&mut self.plugin_page.after_refresh);
        // The page may have closed while the registry was being read. Holding
        // the answer then would keep the catalog, its entries and its icons
        // alive with no page to show them, which is exactly what closing it is
        // for.
        if !self.plugin_page.open {
            return Vec::new();
        }
        match result {
            Ok(registry) => {
                if !registry.refused.is_empty() {
                    tracing::warn!(
                        entries = registry.refused.len(),
                        "rejected invalid plugin marketplace entries"
                    );
                }
                let installed = self.plugins_page().installed;
                if let Some(warning) = registry.warnings(&installed).into_iter().next() {
                    self.state.notice = Some(crate::application::Notice::Error(warning));
                }
                self.plugin_page.catalog = Catalog::Ready(Arc::clone(&registry.listings));
                self.plugin_page.read_at = std::time::Instant::now().checked_sub(registry.age());
                self.plugin_page.registry = Some(Arc::from(registry));
            }
            // Read again and it failed: the list keeps the copy it has, and an
            // update goes by that, as it would have without the second read.
            Err(error) if refreshed && self.plugin_page.registry.is_some() => {
                self.state.notice = Some(crate::application::Notice::Error(format!(
                    "The marketplace couldn't be read again ({error}), so this is the copy \
                     read earlier."
                )));
            }
            Err(error) => {
                self.plugin_page.catalog = Catalog::Failed(error);
                self.plugin_page.registry = None;
            }
        }
        let mut effects = Vec::new();
        for then in waiting {
            if let Then::One(plugin) = &then {
                self.plugin_page.progress.remove(plugin);
            }
            effects.extend(self.plugins_update_then(then));
        }
        effects
    }

    /// Reads the registry again in the background. Whether it was asked: it is
    /// not when there is no plugin system, and it is already when one is
    /// being read.
    fn plugins_catalog_refresh(&mut self) -> bool {
        if self.plugin_page.refreshing {
            return true;
        }
        let Some(plugins) = self.state.plugins.as_mut() else {
            return false;
        };
        self.plugin_page.refreshing = true;
        plugins.catalog(marketplace::registry(), true);
        true
    }

    /// An update, or Update all: by what the registry says now. A copy read a
    /// minute ago or more is read again first (once, for any number of
    /// updates pressed meanwhile), and the update starts when it lands.
    fn plugins_update_fresh(&mut self, then: Then) -> Vec<AppEffect> {
        let stale = self.plugin_page.open
            && self.plugin_page.registry.is_some()
            && self
                .plugin_page
                .read_at
                .is_some_and(|at| at.elapsed() > CATALOG_FRESH);
        if stale && self.plugins_catalog_refresh() {
            // The row says so while the registry is read.
            if let Then::One(plugin) = &then {
                self.plugin_page
                    .progress
                    .insert(plugin.clone(), Progress::Fetching);
            }
            self.plugin_page.after_refresh.push(then);
            return vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)];
        }
        self.plugins_update_then(then)
    }

    fn plugins_update_then(&mut self, then: Then) -> Vec<AppEffect> {
        match then {
            Then::One(plugin) => self.plugins_update(&plugin),
            Then::All => self.plugins_update_all(),
            Then::Many(plugins) => self.plugins_update_these(Some(&plugins)),
        }
    }

    /// The window came back to the front with the page open: a registry copy
    /// read some minutes ago is read again, so the list and the updates it
    /// offers are what the registry holds now.
    pub(in crate::application) fn plugins_catalog_revisit(&mut self) -> Vec<AppEffect> {
        let old = self
            .plugin_page
            .read_at
            .is_some_and(|at| at.elapsed() > CATALOG_REVISIT);
        if self.plugin_page.open
            && self.plugin_page.registry.is_some()
            && old
            && self.plugins_catalog_refresh()
        {
            return vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)];
        }
        Vec::new()
    }

    /// Reads the marketplace when the page opens, once per time it is open. A
    /// forced ask is the tab's own: showing it again after a failure tries
    /// again.
    fn plugins_catalog_ask(&mut self, forced: bool) -> Vec<AppEffect> {
        let loaded = matches!(self.plugin_page.catalog, Catalog::Ready(_));
        let busy = matches!(self.plugin_page.catalog, Catalog::Loading);
        if busy || loaded || (!forced && self.plugin_page.asked) {
            return Vec::new();
        }
        self.plugin_page.asked = true;
        match self.state.plugins.as_mut() {
            Some(plugins) => {
                self.plugin_page.catalog = Catalog::Loading;
                plugins.catalog(marketplace::registry(), forced);
            }
            None => {
                self.plugin_page.catalog =
                    Catalog::Failed(self.plugins_unavailable("there's no marketplace to browse"));
            }
        }
        vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
    }

    /// The page opened: the marketplace is read if it isn't already.
    fn plugins_catalog_open(&mut self) -> Vec<AppEffect> {
        self.plugin_page.open = true;
        self.plugins_catalog_ask(false)
    }

    /// The page closed: the catalog, its entries and its icons' bytes go, and
    /// so do the decoded pictures the rows asked for. Only the disk snapshot stays.
    fn plugins_catalog_close(&mut self) -> Vec<AppEffect> {
        let held = !matches!(self.plugin_page.catalog, Catalog::Unloaded)
            || self.plugin_page.registry.is_some();
        self.plugin_page.catalog = Catalog::Unloaded;
        self.plugin_page.registry = None;
        // Keep outstanding asks so replies still require their marketplace
        // listing and cannot be mistaken for a manual URL install.
        self.plugin_page.ready.clear();
        self.plugin_page.progress.clear();
        self.plugin_page.bulk = None;
        self.plugin_page.updating.clear();
        self.plugin_page.asked = false;
        self.plugin_page.open = false;
        // What was read from other clients goes with the page, unless plugins
        // are still being brought over.
        if self.plugin_page.bring.current.is_none() && self.plugin_page.bring.queue.is_empty() {
            self.plugin_page.bring = BringState::default();
        }
        self.plugin_page.read_at = None;
        self.plugin_page.refreshing = false;
        self.plugin_page.after_refresh.clear();
        let forgot = self.forget_plugin_icons();
        if held || forgot {
            vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
        } else {
            Vec::new()
        }
    }

    /// Drops the pictures the marketplace's rows had decoded, which were only
    /// ever on screen while the page was open.
    fn forget_plugin_icons(&mut self) -> bool {
        let icons: Vec<String> = {
            let state = &self.state;
            state
                .pictures
                .keys()
                .filter(|url| marketplace::icon_id(url).is_some())
                .cloned()
                .collect()
        };
        for url in &icons {
            self.state.pictures.remove(url);
        }
        self.requested_pictures
            .retain(|url| marketplace::icon_id(url).is_none());
        if !icons.is_empty() {
            self.state.picture_changes += 1;
        }
        !icons.is_empty()
    }

    /// Install on a marketplace card, or on the plugin's own page, which was
    /// `read`: the entry it lists pins a commit and a hash, and the fetch
    /// that follows is checked against both.
    fn plugins_install_listed(&mut self, plugin: &str, read: bool) -> Vec<AppEffect> {
        let Some(entry) = self
            .plugin_page
            .registry
            .as_deref()
            .and_then(|registry| registry.entry(plugin))
            .cloned()
        else {
            self.state.notice = Some(crate::application::Notice::Error(format!(
                "The marketplace doesn't list {plugin}. Reload the page to read it again."
            )));
            return Vec::new();
        };
        let url = entry.url();
        let ask = if read {
            Ask::InstallRead {
                id: entry.id,
                capabilities: entry.capabilities,
                network: entry.network,
            }
        } else {
            Ask::Install { id: entry.id }
        };
        self.plugins_find(url, Some(ask));
        vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
    }

    /// Update: the marketplace's entry pins the commit to go to; a plugin from
    /// a URL is fetched again at its own ref, and its own source, since no
    /// registry lists it (`docs/plugins/host.md`: URL installs stay manual).
    fn plugins_update(&mut self, plugin: &str) -> Vec<AppEffect> {
        let installed = self
            .plugins_page()
            .installed
            .into_iter()
            .find(|installed| installed.id == plugin);
        // The registry's entry is the pin to go to for a plugin that came
        // from the marketplace, or from the repository the entry names. One
        // the person installed from a URL of their own (a fork, a branch) is
        // updated from there: an entry that happens to share its id, listed
        // after the install, doesn't take its place.
        let asked = self
            .plugin_page
            .registry
            .as_deref()
            .and_then(|registry| registry.entry(plugin))
            .filter(|entry| {
                installed
                    .as_ref()
                    .is_none_or(|installed| entry.tracks(installed))
            })
            .map(|entry| entry.url());
        let listed = asked.is_some();
        let url = match asked {
            Some(url) => url,
            None => {
                let Some(installed) = installed else {
                    return Vec::new();
                };
                if installed.source.is_empty() {
                    self.state.notice = Some(crate::application::Notice::Error(format!(
                        "{} comes from a folder, and reloads when its files change, so there is \
                         nothing to update from.",
                        installed.name
                    )));
                    return Vec::new();
                }
                let mut url = installed.source.clone();
                let named = !matches!(installed.reference.as_str(), "" | "HEAD");
                if named {
                    url.push_str("#ref=");
                    url.push_str(&installed.reference);
                }
                if !installed.path.is_empty() {
                    url.push_str(if named { "&path=" } else { "#path=" });
                    url.push_str(&installed.path);
                }
                url
            }
        };
        self.plugins_find(
            url,
            Some(Ask::Update {
                id: plugin.to_owned(),
                listed,
            }),
        );
        vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
    }

    /// The pictures the page's rows and cards ask for: an icon's address is
    /// decoded here from the bytes the plugin was installed with, or else the
    /// catalog's own, so one that isn't listed costs nothing and a picture is
    /// made only where it shows. Everything else goes on to the backend, which
    /// is what fetches pictures from the network.
    #[cfg(feature = "plugins")]
    pub(in crate::application) fn plugin_icons(&mut self, urls: Vec<String>) -> Vec<String> {
        if !urls.iter().any(|url| marketplace::icon_id(url).is_some()) {
            return urls;
        }
        let registry = self.plugin_page.registry.clone();
        let installed = self
            .state
            .plugins
            .as_deref()
            .map(|plugins| plugins.page().installed)
            .unwrap_or_default();
        let mut rest: Vec<String> = Vec::with_capacity(urls.len());
        for url in urls {
            let Some(id) = marketplace::icon_id(&url) else {
                rest.push(url);
                continue;
            };
            if self.state.pictures.contains_key(&url) {
                continue;
            }
            let own = installed
                .iter()
                .find(|plugin| plugin.id == id)
                .and_then(|plugin| plugin.icon.clone());
            // One with no picture to give is remembered as asked for, or the
            // window would ask again as soon as it was answered.
            let Some(bytes) = own.or_else(|| registry.as_ref()?.icon(&url)) else {
                self.requested_pictures.insert(url);
                continue;
            };
            let Some(picture) =
                crate::chat::decode_picture(&bytes, marketplace::ICON_SIDE, marketplace::ICON_SIDE)
            else {
                tracing::debug!(
                    bytes = bytes.len(),
                    "could not decode a plugin marketplace icon"
                );
                self.requested_pictures.insert(url);
                continue;
            };
            self.keep_picture(url, Arc::new(picture));
        }
        rest
    }

    /// Why nothing can be installed, or a folder loaded, when the plugin
    /// system isn't open. A run started with `--no-plugins` is the person's own
    /// choice, so it says so rather than blaming a system that didn't fail.
    fn plugins_unavailable(&self, then: &str) -> String {
        if crate::plugins::safe_mode() {
            format!("Plugins are off in this run (--no-plugins), so {then}.")
        } else {
            format!("The plugin system isn't running, so {then}.")
        }
    }

    /// Writes what the review showed into the store, which is what Install
    /// means. The page then lists it, and nothing is running until it is
    /// enabled.
    fn plugins_install(&mut self) -> Vec<AppEffect> {
        let Some(fetched) = self.plugin_page.fetched.take() else {
            return Vec::new();
        };
        let id = fetched.id.to_string();
        let source = fetched.source.clone();
        // Turns on afterwards only when Advanced's switch says so: otherwise
        // its row offers the switch.
        let mut effects = Vec::new();
        if self.plugins_install_fetched(fetched, &id, &mut effects) {
            self.plugin_page.find = Find::Idle;
            self.plugin_page.fetched = None;
            return effects;
        }
        let why = match self.plugin_page.progress.get(&id) {
            Some(Progress::Failed(why)) => why.clone(),
            _ => "it couldn't be written".to_owned(),
        };
        self.plugin_page.find = Find::Failed {
            url: source,
            error: FetchError::Unreachable(why),
        };
        effects
    }

    /// A selection's installs: those already installed or no longer listed
    /// are passed over with the reason, and the rest go one after another.
    fn plugins_bulk_start(&mut self, plugins: &[String], turn_on: bool) -> Vec<AppEffect> {
        if self
            .plugin_page
            .bulk
            .as_ref()
            .is_some_and(|run| !run.rows.iter().all(|row| bulk_done(&row.state)))
        {
            return Vec::new();
        }
        let installed: Vec<String> = self
            .plugins_page()
            .installed
            .into_iter()
            .map(|installed| installed.id)
            .collect();
        let mut run = BulkRun {
            reviewed: self.plugin_page.reviewed_catalog(),
            rows: Vec::new(),
            queue: std::collections::VecDeque::new(),
            turn_on,
        };
        for id in plugins {
            if run.rows.iter().any(|row| row.id == *id) {
                continue;
            }
            let entry = self
                .plugin_page
                .registry
                .as_deref()
                .and_then(|registry| registry.entry(id));
            let name = entry.map_or_else(|| id.clone(), |entry| entry.name.clone());
            let state = if installed.contains(id) {
                BulkState::Skipped("already installed".into())
            } else if entry.is_none() {
                BulkState::Failed("the marketplace doesn't list it any more".into())
            } else {
                run.queue.push_back(id.clone());
                BulkState::Waiting
            };
            run.rows.push(BulkRow {
                id: id.clone(),
                name,
                state,
            });
        }
        self.plugin_page.bulk = Some(run);
        self.plugins_bulk_next();
        vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
    }

    /// Starts the selection's next plugin, when none of it is being read.
    fn plugins_bulk_next(&mut self) {
        loop {
            let Some(run) = self.plugin_page.bulk.as_mut() else {
                return;
            };
            if run
                .rows
                .iter()
                .any(|row| matches!(row.state, BulkState::Fetching | BulkState::Installing))
            {
                return;
            }
            let Some(id) = run.queue.pop_front() else {
                return;
            };
            run.state(&id, BulkState::Fetching);
            let url = self
                .plugin_page
                .registry
                .as_deref()
                .and_then(|registry| registry.entry(&id))
                .map(marketplace::Entry::url);
            let Some(url) = url else {
                if let Some(run) = self.plugin_page.bulk.as_mut() {
                    run.state(&id, BulkState::Failed("the marketplace was closed".into()));
                }
                continue;
            };
            self.plugin_page.progress.remove(&id);
            self.plugins_find(url, Some(Ask::Bulk { id: id.clone() }));
            // One that couldn't even start has its reason already.
            if let Some(Progress::Failed(why)) = self.plugin_page.progress.get(&id).cloned()
                && let Some(run) = self.plugin_page.bulk.as_mut()
            {
                run.state(&id, BulkState::Failed(why));
                continue;
            }
            return;
        }
    }

    /// Stops what a selection has not started; once it is over, dismisses its
    /// summary.
    fn plugins_bulk_end(&mut self) -> Vec<AppEffect> {
        let Some(run) = self.plugin_page.bulk.as_mut() else {
            return Vec::new();
        };
        for row in &mut run.rows {
            if row.state == BulkState::Waiting {
                row.state = BulkState::Skipped("stopped before it started".into());
            }
        }
        run.queue.clear();
        if run.rows.iter().all(|row| bulk_done(&row.state)) {
            self.plugin_page.bulk = None;
        }
        vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
    }

    /// Writes a `.js` file the person picked into the store.
    ///
    /// The plugin it becomes is installed and off: nothing runs until they
    /// enable it, which is the choice the row offers next.
    fn plugins_install_script(&mut self, path: &std::path::Path) -> Vec<AppEffect> {
        let fetched = match installing::from_script(path) {
            Ok(fetched) => fetched,
            Err(error) => {
                self.state.notice = Some(crate::application::Notice::Error(error));
                return Vec::new();
            }
        };
        let name = fetched.review().name;
        let Some(plugins) = self.state.plugins.as_mut() else {
            self.state.notice = Some(crate::application::Notice::Error(
                self.plugins_unavailable("nothing can be installed"),
            ));
            return Vec::new();
        };
        match plugins.install(&fetched.into_package()) {
            // The row it becomes offers the switch, so nothing has to say so.
            Ok(()) => vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)],
            Err(error) => {
                self.state.notice = Some(crate::application::Notice::Error(format!(
                    "Couldn't install {name}: {error:#}"
                )));
                Vec::new()
            }
        }
    }

    /// Installs a plugin from a folder and watches it, so a save in that folder
    /// reloads it: the development loop.
    fn plugins_load_folder(&mut self, folder: &std::path::Path) -> Vec<AppEffect> {
        let Some(plugins) = self.state.plugins.as_mut() else {
            self.state.notice = Some(crate::application::Notice::Error(
                self.plugins_unavailable("no folder can be loaded"),
            ));
            return Vec::new();
        };
        match plugins.load_folder(folder) {
            Ok(plugin) => {
                self.state.notice = Some(crate::application::Notice::Error(format!(
                    "{plugin} is loaded from {} and reloads when it changes.",
                    folder.display()
                )));
                vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)]
            }
            Err(error) => {
                self.state.notice = Some(crate::application::Notice::Error(format!(
                    "Couldn't load {}: {error:#}",
                    folder.display()
                )));
                Vec::new()
            }
        }
    }

    /// Removes a plugin from the store, and its data when asked.
    fn plugins_remove(&mut self, plugin: &str, delete_data: bool) -> Vec<AppEffect> {
        let parsed = match PluginId::parse(plugin) {
            Ok(id) => id,
            Err(error) => {
                self.state.notice = Some(crate::application::Notice::Error(format!(
                    "Couldn't remove {plugin}: {error}"
                )));
                return Vec::new();
            }
        };
        let Some(plugins) = self.state.plugins.as_mut() else {
            return Vec::new();
        };
        match plugins.uninstall(&parsed, delete_data) {
            Ok(()) => vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)],
            Err(error) => {
                self.state.notice = Some(crate::application::Notice::Error(format!(
                    "Couldn't remove {plugin}: {error}"
                )));
                Vec::new()
            }
        }
    }

    /// Goes back to the version an install replaced.
    fn plugins_roll_back(&mut self, plugin: &str) -> Vec<AppEffect> {
        let Some(plugins) = self.state.plugins.as_mut() else {
            return Vec::new();
        };
        let parsed = match PluginId::parse(plugin) {
            Ok(id) => id,
            Err(error) => {
                self.state.notice = Some(crate::application::Notice::Error(format!(
                    "Couldn't roll {plugin} back: {error}"
                )));
                return Vec::new();
            }
        };
        match plugins.roll_back(&parsed) {
            Ok(()) => vec![AppEffect::Plugin(crate::application::plugins::Effect::Page)],
            Err(error) => {
                self.state.notice = Some(crate::application::Notice::Error(format!(
                    "Couldn't roll {plugin} back: {error}"
                )));
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run with no plugin system open still answers the page: nothing is
    /// installed, and the only question left is whether plugins could run.
    #[test]
    fn the_page_without_a_runtime_has_no_plugins() {
        let app = Application::default();
        let view = app.plugins_page();
        assert!(view.installed.is_empty(), "nothing is installed");
        // Whether the helper sits beside this test binary is the machine's
        // business; either answer is the truth while no runtime is open.
        assert!(matches!(view.helper, Helper::Stopped | Helper::Missing));
    }

    /// A picked `.js` becomes a row: installed, not enabled, and drawn again
    /// at once.
    #[test]
    fn a_picked_file_shows_up_installed_and_off() {
        let directory = tempfile::tempdir().expect("a data directory");
        let source = tempfile::tempdir().expect("a folder to pick from");
        let module = source.path().join("echo.js");
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testing/plugins/bad_answer.js"),
            &module,
        )
        .expect("a module");
        // A plugin is its manifest: the module alone declares no command and
        // nothing to reach.
        std::fs::write(
            source.path().join("yapfast-plugin.json"),
            r#"{
                "api": 2, "id": "local.echo", "name": "Echo", "version": "0.1.0",
                "script": "echo.js", "limits": { "memory_pages": 64 },
                "permissions": { "capabilities": [], "network": [] }
            }"#,
        )
        .expect("its manifest");

        let mut app = Application::default();
        let (events, _received) = tokio::sync::mpsc::unbounded_channel();
        app.open_plugins(directory.path(), "0.3.0", events);

        let effects = app.plugins_page_request(Request::InstallScript(module));
        assert_eq!(effects.len(), 1, "the page draws itself again");

        let view = app.plugins_page();
        assert_eq!(view.installed.len(), 1, "it is listed");
        assert_eq!(view.installed[0].id, "local.echo");
        assert!(!view.installed[0].enabled, "and off until the person says");
        assert_eq!(view.installed[0].status, crate::plugins::page::Status::Off);
    }

    /// The page's requests that the runtime can't do yet answer nothing rather
    /// than failing, so a page with a marketplace tab and no marketplace still
    /// works.
    ///
    /// Finding a plugin is answered without a runtime too: the page says why
    /// rather than staying on a spinner, which is one redraw and no fetch.
    #[test]
    fn finding_a_plugin_without_a_runtime_says_why() {
        let mut app = Application::default();
        let effects = app.plugins_page_request(Request::Find {
            url: "https://example.org/ada/word-filter".into(),
        });
        assert_eq!(effects.len(), 1, "one redraw");
        assert!(matches!(app.plugin_page.find, Find::Failed { .. }));
    }

    /// A setting changed on the page is checked, kept and shown: the runtime
    /// reads the schema its manifest declares, refuses what it can't take in
    /// plain words, and writes down what it can, with nothing running and no
    /// restart.
    #[test]
    fn a_setting_changed_on_the_page_is_checked_and_stored() {
        use crate::plugins::settings::{Edit, Input, Value as SettingValue};

        let (mut app, _held) = with_settings_plugin();

        let effects = app.plugins_page_request(Request::Setting {
            plugin: "local.settings".into(),
            edit: Edit::Set {
                key: "mode".into(),
                value: Input::Text("hide".into()),
            },
        });
        assert_eq!(effects.len(), 1, "the page draws itself again");

        // A value the form can't take changes nothing, and says why under its
        // field: the refusal is the runtime's, because the page's own copy of
        // the form is read back from the store.
        app.plugins_page_request(Request::Setting {
            plugin: "local.settings".into(),
            edit: Edit::Set {
                key: "shortest".into(),
                value: Input::Text("banana".into()),
            },
        });
        let view = app.plugins_page();
        let form = &view.installed[0].settings;
        assert!(
            form.refused.contains_key("shortest"),
            "a refused value keeps its reason: {:?}",
            form.refused
        );
        assert_eq!(
            form.values.get("shortest"),
            Some(&SettingValue::Integer(3)),
            "and the value it had"
        );

        // What was taken is written down. The store writes on a thread of its
        // own, once 500 ms pass without another change.
        std::thread::sleep(std::time::Duration::from_millis(700));
        let view = app.plugins_page();
        assert_eq!(
            view.installed[0].settings.values.get("mode"),
            Some(&SettingValue::Text("hide".into())),
            "the page reads back what it stored"
        );
        assert!(
            view.installed[0].settings.refused.contains_key("shortest"),
            "a refusal stays until that field changes, not until any does"
        );

        // A value the field does take clears it.
        app.plugins_page_request(Request::Setting {
            plugin: "local.settings".into(),
            edit: Edit::Set {
                key: "shortest".into(),
                value: Input::Text("5".into()),
            },
        });
        let view = app.plugins_page();
        assert!(
            view.installed[0].settings.refused.is_empty(),
            "a field that changed forgets its refusal: {:?}",
            view.installed[0].settings.refused
        );
        let mut stored = None;
        for _ in 0..20 {
            stored = app.plugins_page().installed[0]
                .settings
                .values
                .get("shortest")
                .cloned();
            if stored == Some(SettingValue::Integer(5)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(
            stored,
            Some(SettingValue::Integer(5)),
            "and the value it took is written down"
        );
    }

    /// A plugin whose manifest declares two settings, installed but off: the
    /// form is the manifest's, so it exists without anything running.
    fn settings_plugin() -> installing::Fetched {
        let manifest = r#"{
            "api": 2, "id": "local.settings", "name": "Settings", "version": "0.1.0",
            "script": "plugin.js", "limits": { "memory_pages": 64 },
            "permissions": { "capabilities": [], "network": [] },
            "settings": [
                { "key": "mode", "type": "select", "label": "When a word matches",
                  "default": "replace", "options": ["hide", "replace"] },
                { "key": "shortest", "type": "integer", "label": "Shortest word",
                  "min": 1, "max": 20, "default": 3 }
            ]
        }"#;
        let mut fetched = fetched_plugin("local.settings", "Settings", &[]);
        fetched.manifest = manifest.to_owned();
        fetched.source = "https://codeberg.org/ada/sample".into();
        fetched.reference.clear();
        fetched.path.clear();
        fetched
    }

    fn with_settings_plugin() -> (
        Application,
        (
            tempfile::TempDir,
            tokio::sync::mpsc::UnboundedReceiver<crate::chat::Event>,
        ),
    ) {
        let fetched = settings_plugin();
        let (mut app, held) = marketplace_with(&[(&fetched, "Settings", &[])]);
        app.state
            .plugins
            .as_mut()
            .unwrap()
            .install(&fetched.into_package())
            .unwrap();
        (app, held)
    }

    fn bring_item(id: &str, settings: serde_json::Value) -> page::BringItem {
        page::BringItem {
            id: id.into(),
            name: "Settings".into(),
            theirs: "TheirSettings".into(),
            settings: settings
                .as_object()
                .expect("an object")
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            unknown: vec!["leftOver".into()],
        }
    }

    fn brought(app: &Application) -> Vec<page::Brought> {
        match &app.plugins_page().bring.run {
            page::BringRun::Done(done) => done.to_vec(),
            other => panic!("still {other:?}"),
        }
    }

    /// A plugin brought over that is installed already is turned on and set
    /// up: each value checked by its setting, a number past the range at its
    /// nearest end, and what can't be used said with why.
    #[test]
    fn bringing_an_installed_plugin_turns_it_on_with_their_settings() {
        let (mut app, _held) = with_settings_plugin();

        app.plugins_page_request(Request::Bring {
            items: vec![bring_item(
                "local.settings",
                serde_json::json!({"mode": "hide", "shortest": 99, "nope": true, "mode2": 1}),
            )],
            powerful: false,
        });
        let done = brought(&app);
        assert_eq!(done.len(), 1);
        let one = &done[0];
        assert_eq!(one.result, Ok(()));
        assert!(one.already, "it was installed");
        assert_eq!(one.applied, ["mode", "shortest"]);
        let refused: Vec<&str> = one.refused.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(refused, ["mode2", "nope"]);
        assert_eq!(one.unknown, ["leftOver"]);
        // The store writes on a thread of its own, once 500 ms pass without
        // another change, and the page reads back what it stored.
        let mut stored = None;
        for _ in 0..30 {
            let view = app.plugins_page();
            let plugin = view.plugin("local.settings").expect("installed");
            assert!(plugin.enabled, "turned on");
            stored = Some((
                plugin.settings.values.get("shortest").cloned(),
                plugin.settings.values.get("mode").cloned(),
            ));
            if stored.as_ref().is_some_and(|(shortest, _)| {
                *shortest == Some(crate::plugins::settings::Value::Integer(20))
            }) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(
            stored,
            Some((
                Some(crate::plugins::settings::Value::Integer(20)),
                Some(crate::plugins::settings::Value::Text("hide".into()))
            )),
            "99 is past 20: it comes over as 20"
        );
    }

    /// A plugin the marketplace doesn't list (or with no marketplace read)
    /// isn't fetched from anywhere else: the summary says so, and the rest
    /// carry on.
    #[test]
    fn bringing_a_plugin_the_marketplace_doesnt_list_says_why() {
        let (mut app, _held) = with_settings_plugin();
        app.plugins_page_request(Request::Bring {
            items: vec![
                bring_item("io.example.missing", serde_json::json!({})),
                bring_item("local.settings", serde_json::json!({})),
            ],
            powerful: false,
        });
        let done = brought(&app);
        assert_eq!(done.len(), 2);
        assert!(
            done[0]
                .result
                .as_ref()
                .unwrap_err()
                .contains("doesn't list")
        );
        assert_eq!(done[1].result, Ok(()));
    }

    #[test]
    fn importing_skips_an_installed_copy_outside_the_review() {
        let id = "local.settings";
        for case in [
            "fork",
            "branch",
            "path",
            "revision",
            "module",
            "permissions",
            "powerful",
            "closed",
        ] {
            let mut fetched = settings_plugin();
            let listed: &[&str] = if case == "powerful" {
                &["fs.full"]
            } else {
                &[]
            };
            let (mut app, _held) = marketplace_with(&[(&fetched, "Settings", listed)]);
            match case {
                "fork" => fetched.source = "https://codeberg.org/other/sample".into(),
                "branch" => fetched.reference = "test".into(),
                "path" => fetched.path = "other".into(),
                "revision" => fetched.rev = "b".repeat(40),
                "module" => {
                    fetched.module =
                        Some(include_bytes!("../../../../../testing/plugins/echo.js").to_vec());
                }
                "permissions" | "powerful" => {
                    fetched.manifest = fetched
                        .manifest
                        .replace(r#""capabilities": []"#, r#""capabilities": ["fs.full"]"#);
                }
                "closed" => app.plugin_page.registry = None,
                _ => unreachable!(),
            }
            app.state
                .plugins
                .as_mut()
                .unwrap()
                .install(&fetched.into_package())
                .unwrap();
            let before = app
                .plugins_page()
                .plugin(id)
                .unwrap()
                .settings
                .values
                .clone();
            app.plugins_page_request(Request::Bring {
                items: vec![bring_item(id, serde_json::json!({"mode": "hide"}))],
                powerful: case != "powerful",
            });
            assert!(brought(&app)[0].result.is_err(), "{case}");
            let page = app.plugins_page();
            let installed = page.plugin(id).unwrap();
            assert!(!installed.enabled, "{case}");
            assert_eq!(installed.settings.values, before, "{case}");
        }
    }

    #[test]
    fn an_import_can_only_install_what_the_person_reviewed() {
        let id = "org.example.import";
        for case in [
            "matching",
            "wrong_id",
            "closed",
            "replaced",
            "revision",
            "module",
            "capability",
            "host",
            "blocking",
        ] {
            let declared = if case == "blocking" {
                "messages.intercept"
            } else {
                "network"
            };
            let mut fetched = fetched_plugin(id, "Import", &[declared]);
            let (mut app, _held) = marketplace_with(&[(&fetched, "Import", &[declared])]);
            app.plugin_page.bring.reviewed = app.plugin_page.reviewed_catalog();
            app.plugin_page.bring.powerful = true;
            app.plugin_page.bring.total = 1;
            app.plugin_page.bring.current = Some(bring_item(id, serde_json::json!({})));
            let url = asked(&mut app, &fetched, Ask::Bring { id: id.into() });
            match case {
                "closed" => {
                    app.plugins_page_request(Request::Close);
                }
                "replaced" => {
                    let (other, _held) = marketplace_with(&[(&fetched, "Import", &[declared])]);
                    app.plugin_page.registry = other.plugin_page.registry;
                }
                "wrong_id" => fetched = fetched_plugin("org.example.other", "Other", &[declared]),
                "revision" => fetched.rev = "b".repeat(40),
                "module" => fetched.module.as_mut().unwrap().push(0),
                "capability" => fetched = fetched_plugin(id, "Import", &["storage"]),
                "host" => {
                    fetched.manifest = fetched
                        .manifest
                        .replace("\"network\":[]", "\"network\":[\"example.org\"]");
                    assert_eq!(fetched.review().network, ["example.org"]);
                }
                "blocking" => {
                    fetched.manifest =
                        fetched
                            .manifest
                            .replacen('{', r#"{"on_failure":"block","#, 1);
                    assert!(fetched.review().blocks);
                }
                _ => {}
            }
            app.plugins_fetched(url, Ok(fetched));
            let done = brought(&app);
            assert_eq!(done.len(), 1);
            let accepted = case == "matching";
            assert_eq!(
                done[0].result.is_ok(),
                accepted,
                "{case}: {:?}",
                done[0].result
            );
            assert_eq!(
                app.plugins_page().plugin(id).map(|p| p.enabled),
                accepted.then_some(true),
                "{case}"
            );
            app.plugins_page_request(Request::ForgetClients);
            assert!(matches!(app.plugins_page().bring.run, page::BringRun::Idle));
        }
    }

    /// Nothing is read from another client unless asked: a page opened and
    /// closed has looked nowhere.
    #[test]
    fn the_page_looks_for_no_client_on_its_own() {
        let mut app = Application::default();
        app.plugins_page_request(Request::Open);
        assert!(app.plugins_page().bring.found.is_none());
        app.plugins_page_request(Request::ReadClientFolder(
            "/nonexistent/yapfast-test".into(),
        ));
        assert!(app.plugins_page().bring.problem.is_some());
        app.plugins_page_request(Request::Close);
        assert!(
            app.plugins_page().bring.problem.is_none(),
            "closing forgets it"
        );
    }

    #[test]
    fn requests_the_runtime_cannot_do_answer_nothing() {
        let mut app = Application::default();
        for request in [
            Request::Close,
            Request::Confirm,
            Request::SetEnabled {
                plugin: "not a plugin id".into(),
                enabled: true,
            },
        ] {
            assert!(
                app.plugins_page_request(request).is_empty(),
                "nothing to do without a runtime"
            );
        }
    }

    /// The Advanced pickers apply at once: each changes its own number, keeps
    /// the other as it was, and redraws the page once with the pair in force.
    #[test]
    fn the_advanced_limits_apply_at_once_and_only_their_own_number() {
        let directory = tempfile::tempdir().expect("a data directory");
        let mut app = Application::default();
        let (events, _received) = tokio::sync::mpsc::unbounded_channel();
        app.open_plugins(directory.path(), "0.0.0", events);

        let effects = app.plugins_page_request(Request::SetMemoryBudget(512));
        assert_eq!(effects.len(), 1, "one redraw");
        let view = app.plugins_page();
        assert_eq!(view.advanced.memory_budget, 512);
        assert_eq!(
            view.advanced.idle_minutes, 5,
            "the idle time is untouched by the budget"
        );

        let effects = app.plugins_page_request(Request::SetIdleMinutes(15));
        assert_eq!(effects.len(), 1, "one redraw");
        let view = app.plugins_page();
        assert_eq!(
            view.advanced.memory_budget, 512,
            "the budget is untouched by the idle time"
        );
        assert_eq!(view.advanced.idle_minutes, 15);
    }

    /// Without a plugin runtime the pickers move and change nothing: the page
    /// keeps showing the pair the helper would run with.
    #[test]
    fn the_advanced_limits_without_a_runtime_stay_the_defaults() {
        let mut app = Application::default();
        for request in [Request::SetMemoryBudget(512), Request::SetIdleMinutes(15)] {
            assert!(
                app.plugins_page_request(request).is_empty(),
                "nothing to do without a runtime"
            );
        }
        let view = app.plugins_page();
        assert_eq!(view.advanced.memory_budget, 2048);
        assert_eq!(view.advanced.idle_minutes, 5);
    }

    /// The page opening without a runtime says why the marketplace is empty
    /// rather than staying on a spinner; closing it drops what was there.
    #[test]
    fn the_marketplace_without_a_runtime_says_why_it_is_empty() {
        let mut app = Application::default();
        assert_eq!(
            app.plugins_page_request(Request::Open).len(),
            1,
            "one redraw"
        );
        assert!(matches!(app.plugin_page.catalog, Catalog::Failed(_)));
        // Nothing to browse, so the tab's state goes back to Unloaded, which
        // is one redraw and nothing held.
        assert_eq!(app.plugins_page_request(Request::Close).len(), 1);
        assert!(matches!(app.plugins_page().catalog, Catalog::Unloaded));
        // An install from a listing nobody read says so rather than hanging.
        assert!(
            app.plugins_page_request(Request::Install {
                plugin: "com.example.word-filter".into()
            })
            .is_empty()
        );
        assert!(
            app.state.notice.is_some(),
            "it says the marketplace doesn't list it"
        );
    }

    /// The marketplace's catalog, and the icons it holds, exist only while the
    /// page is open: closing it drops the whole catalog, and nothing keeps a
    /// copy.
    #[test]
    fn closing_the_page_drops_the_catalog_and_its_icons() {
        let mut app = Application::default();
        let catalog = registry(Some(webp_fixture()));
        assert_eq!(catalog.icon_count(), 1, "its icon's bytes are held");
        app.plugin_page.catalog = Catalog::Ready(std::sync::Arc::clone(&catalog.listings));
        app.plugin_page.registry = Some(std::sync::Arc::new(catalog));
        app.plugin_page.asked = true;
        app.plugin_page.open = true;
        assert!(matches!(app.plugins_page().catalog, Catalog::Ready(_)));

        let effects = app.plugins_page_request(Request::Close);
        assert_eq!(effects.len(), 1, "the page draws itself again");
        assert!(
            app.plugin_page.registry.is_none(),
            "the entries and the icons' bytes are gone"
        );
        assert!(matches!(app.plugins_page().catalog, Catalog::Unloaded));
    }

    /// A registry read that arrives after the page closed is dropped rather
    /// than held: the page is what keeps a marketplace in memory, and a fetch
    /// in flight when it closes is no exception.
    #[test]
    fn a_catalog_that_arrives_after_the_page_closed_is_dropped() {
        let mut app = Application::default();
        app.plugins_page_request(Request::Open);
        app.plugins_page_request(Request::Close);
        app.plugins_catalog_read(Ok(Box::new(registry(Some(webp_fixture())))));
        assert!(app.plugin_page.registry.is_none(), "nothing is kept");
        assert!(matches!(app.plugins_page().catalog, Catalog::Unloaded));
    }

    /// A plugin in a folder, as a fetch would hand it over, pinned to a commit
    /// the registry below names.
    fn fetched_plugin(id: &str, name: &str, capabilities: &[&str]) -> installing::Fetched {
        let source = tempfile::tempdir().expect("a folder");
        std::fs::copy(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../testing/plugins/bad_answer.js"),
            source.path().join("plugin.js"),
        )
        .expect("a module");
        let capabilities = serde_json::json!(capabilities);
        std::fs::write(
            source.path().join("yapfast-plugin.json"),
            serde_json::json!({
                "api": 2, "id": id, "name": name, "version": "1.0.0",
                "script": "plugin.js", "limits": { "memory_pages": 64 },
                "permissions": { "capabilities": capabilities, "network": [] }
            })
            .to_string(),
        )
        .expect("its manifest");
        let mut fetched = installing::from_folder(source.path()).expect("a plugin");
        fetched.rev = "a".repeat(40);
        fetched
    }

    /// A registry listing `plugins` as they were fetched, each asking for
    /// `listed` capabilities, open on a page with a runtime.
    fn marketplace_with(
        plugins: &[(&installing::Fetched, &str, &[&str])],
    ) -> (
        Application,
        (
            tempfile::TempDir,
            tokio::sync::mpsc::UnboundedReceiver<crate::chat::Event>,
        ),
    ) {
        let directory = tempfile::tempdir().expect("a data directory");
        let mut app = Application::default();
        let (events, received) = tokio::sync::mpsc::unbounded_channel();
        // Nothing here reads what the runtime announces: the fetches the page
        // asks for are answered by the test itself, and the channel is kept
        // open for as long as the test holds the second part.
        app.open_plugins(directory.path(), "0.0.0", events);
        let catalog = listing_at("https://codeberg.org/ada/sample", "", plugins);
        app.plugin_page.catalog = Catalog::Ready(std::sync::Arc::clone(&catalog.listings));
        app.plugin_page.registry = Some(std::sync::Arc::new(catalog));
        app.plugin_page.open = true;
        (app, (directory, received))
    }

    /// The registry [`marketplace_with`] opens, its plugins in `path` of `repo`.
    fn listing_at(
        repo: &str,
        path: &str,
        plugins: &[(&installing::Fetched, &str, &[&str])],
    ) -> crate::plugins::marketplace::Catalog {
        let mut entries = Vec::new();
        let mut ids = Vec::new();
        for (fetched, name, listed) in plugins {
            let id = fetched.id.to_string();
            let written = serde_json::json!({
                "api": 2, "id": id, "name": name, "version": "1.0.0",
                "repo": repo, "path": path,
                "rev": fetched.rev,
                "sha256": crate::plugins::store::sha256(fetched.module.as_deref().unwrap_or_default()),
                "source": repo, "license": "MIT",
                "permissions": { "capabilities": listed, "network": [] }
            });
            entries.push((format!("plugins/{id}.json"), written.to_string()));
            ids.push(id);
        }
        crate::plugins::marketplace::Catalog::read(
            marketplace::REGISTRY,
            &"a".repeat(40),
            &serde_json::json!({ "api": 2, "plugins": ids, "delisted": [] }).to_string(),
            &entries,
            &[],
        )
        .expect("a registry")
    }

    /// The API 1 build of `fetched`, installed from `source` at the commit an
    /// earlier catalog pinned, used, and switched `on` or off.
    fn api_1_install(
        directory: &std::path::Path,
        fetched: &installing::Fetched,
        source: &str,
        on: bool,
    ) {
        let mut store = crate::plugins::store::Store::open(directory).expect("a store");
        let mut manifest: serde_json::Value = serde_json::from_str(&fetched.manifest).unwrap();
        manifest["api"] = 1.into();
        manifest["version"] = "0.9.0".into();
        manifest["wasm"] = "plugin.wasm".into();
        manifest["activation"] = serde_json::json!({ "on": ["startup", "event:message_create"] });
        manifest.as_object_mut().unwrap().remove("script");
        let rev = "0".repeat(40);
        let old = installing::Fetched {
            source: source.into(),
            reference: rev.clone(),
            rev,
            manifest: manifest.to_string(),
            module: Some(b"\0asm".to_vec()),
            ..fetched.clone()
        };
        store.install(&old.into_package()).expect("it installs");
        store.set_enabled(&fetched.id, on).expect("switched");
        store
            .storage_set(&fetched.id, "note", "kept".into(), 1024)
            .expect("stored");
        store.flush();
        std::fs::write(store.settings_path(&fetched.id), r#"{"on":true}"#).expect("its settings");
        let lock = std::fs::read_to_string(store.lock_path()).unwrap();
        std::fs::write(
            store.lock_path(),
            lock.replace("script_sha256", "wasm_sha256"),
        )
        .unwrap();
    }

    /// What `fetched` is once the catalog lists it, as fetching the entry gives it.
    fn from_catalog(mut fetched: installing::Fetched) -> installing::Fetched {
        fetched.source = marketplace::REGISTRY.into();
        fetched.path = "packages/sample".into();
        fetched.reference = fetched.rev.clone();
        fetched
    }

    /// A window over `directory`, its Plugins page showing `catalog`.
    fn page_over(
        directory: &std::path::Path,
        catalog: crate::plugins::marketplace::Catalog,
    ) -> Application {
        let mut app = Application::default();
        let (events, _received) = tokio::sync::mpsc::unbounded_channel();
        app.open_plugins(directory, "0.0.0", events);
        app.plugin_page.registry = Some(std::sync::Arc::new(catalog));
        app.plugin_page.open = true;
        app
    }

    /// Where the plugins came from before the catalog moved, and since.
    const CATALOGS: [&str; 2] = [
        "https://github.com/6gah/yapfast-plugins-catalog",
        "https://github.com/yapfast/plugins",
    ];

    #[test]
    fn update_all_replaces_api_1_installs_from_both_catalog_addresses() {
        for source in CATALOGS {
            let on = from_catalog(fetched_plugin("org.example.on", "On", &["storage"]));
            let off = from_catalog(fetched_plugin("org.example.off", "Off", &["storage"]));
            let directory = tempfile::tempdir().unwrap();
            api_1_install(directory.path(), &on, source, true);
            api_1_install(directory.path(), &off, source, false);
            let catalog = listing_at(
                marketplace::REGISTRY,
                "packages/sample",
                &[(&on, "On", &["storage"]), (&off, "Off", &["storage"])],
            );
            let mut app = page_over(directory.path(), catalog);

            let view = app.plugins_page();
            for plugin in &view.installed {
                assert!(!plugin.enabled, "{source}: it can't run yet");
                let update = plugin.update.as_ref().expect("an update is offered");
                assert!(update.adds.is_empty(), "{source}: {:?}", update.adds);
            }

            app.plugins_page_request(Request::UpdateAll);
            for _ in 0..2 {
                let url = app
                    .plugin_page
                    .asks
                    .keys()
                    .next()
                    .cloned()
                    .expect("a fetch");
                assert!(url.starts_with(&format!("{}@", marketplace::REGISTRY)));
                let fetched = match app.plugin_page.asks[&url].id() {
                    "org.example.on" => &on,
                    _ => &off,
                };
                app.plugins_fetched(url, Ok(fetched.clone()));
            }

            let view = app.plugins_page();
            let mut store = crate::plugins::store::Store::open(directory.path()).unwrap();
            for (fetched, enabled) in [(&on, true), (&off, false)] {
                let plugin = view.plugin(fetched.id.as_str()).expect("still installed");
                assert_eq!(plugin.version, "1.0.0", "{source}");
                assert_eq!(plugin.enabled, enabled, "{source}: the switch is kept");
                assert_eq!(plugin.source, marketplace::REGISTRY);
                assert!(plugin.update.is_none());
                assert_eq!(
                    store.storage_get(&fetched.id, "note"),
                    Some("kept".into()),
                    "{source}"
                );
                assert_eq!(
                    std::fs::read_to_string(store.settings_path(&fetched.id)).unwrap(),
                    r#"{"on":true}"#,
                    "{source}"
                );
            }
        }
    }

    #[test]
    fn an_api_1_install_is_reviewed_before_it_gains_anything() {
        type Ask = fn(&mut serde_json::Value);
        let asks: [(&str, Ask); 6] = [
            ("a capability", |manifest| {
                manifest["permissions"]["capabilities"]
                    .as_array_mut()
                    .unwrap()
                    .push("messages.read".into());
            }),
            ("a host", |manifest| {
                manifest["permissions"]["network"] = serde_json::json!(["example.com"]);
            }),
            ("more of a capability", |manifest| {
                manifest["permissions"]["files"] =
                    serde_json::json!({ "write": true, "scope": "disk" });
            }),
            ("memory", |manifest| {
                manifest["limits"]["memory_pages"] = 65.into();
            }),
            ("blocking sends", |manifest| {
                manifest["on_failure"] = "block".into();
            }),
            ("another link scheme", |manifest| {
                manifest["permissions"]["schemes"] = serde_json::json!(["spotify", "steam"]);
            }),
        ];
        let original = ["fs.full", "messages.intercept", "links.offer"];
        for source in CATALOGS {
            for (what, ask) in asks {
                let id = "org.example.asks";
                let mut old = from_catalog(fetched_plugin(id, "Asks", &[]));
                let mut manifest: serde_json::Value = serde_json::from_str(&old.manifest).unwrap();
                manifest["permissions"] = serde_json::json!({
                    "capabilities": original,
                    "link-hosts": ["open.spotify.com"],
                    "schemes": ["spotify"]
                });
                old.manifest = manifest.to_string();
                let directory = tempfile::tempdir().unwrap();
                api_1_install(directory.path(), &old, source, true);
                let mut new = old;
                ask(&mut manifest);
                new.manifest = manifest.to_string();
                let capabilities = new.review().capabilities;
                let listed: Vec<&str> = capabilities.iter().map(String::as_str).collect();
                let catalog = listing_at(
                    marketplace::REGISTRY,
                    "packages/sample",
                    &[(&new, "Asks", &listed)],
                );
                let mut app = page_over(directory.path(), catalog);
                let added: Vec<String> = capabilities
                    .iter()
                    .filter(|capability| !original.contains(&capability.as_str()))
                    .cloned()
                    .collect();
                let view = app.plugins_page();
                let update = view.plugin(id).unwrap().update.as_ref().expect("an update");
                assert_eq!(update.adds, added, "{source}: {what}");
                app.plugins_page_request(Request::UpdateAll);
                assert_eq!(app.plugin_page.asks.is_empty(), !added.is_empty());

                app.plugins_page_request(Request::Update { plugin: id.into() });
                let url = app
                    .plugin_page
                    .asks
                    .keys()
                    .next()
                    .cloned()
                    .expect("a fetch");
                app.plugins_fetched(url, Ok(new));
                let view = app.plugins_page();
                assert_eq!(
                    view.progress.get(id),
                    Some(&Progress::Waiting),
                    "{source}: {what} needs a yes"
                );
                assert_eq!(view.plugin(id).unwrap().version, "0.9.0");

                app.plugins_page_request(Request::Confirm);
                app.plugins_page_request(Request::Write);
                let view = app.plugins_page();
                let plugin = view.plugin(id).unwrap();
                assert_eq!(plugin.version, "1.0.0", "{source}: {what}");
                assert!(plugin.enabled, "{source}: the switch is kept");
            }
        }
    }

    #[test]
    fn an_unverified_api_1_manifest_cannot_skip_update_review() {
        let id = "org.example.unverified";
        // Even a plugin with no capabilities needs review when the lock
        // can't establish what the person accepted.
        for (missing, capabilities) in [(false, &["storage"][..]), (true, &[][..])] {
            let directory = tempfile::tempdir().unwrap();
            let fetched = from_catalog(fetched_plugin(id, "Unverified", capabilities));
            api_1_install(directory.path(), &fetched, CATALOGS[0], true);
            let store = crate::plugins::store::Store::open(directory.path()).unwrap();
            let path = store.lock_path();
            let mut lock: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            let entry = &mut lock["plugins"][id];
            if missing {
                entry.as_object_mut().unwrap().remove("manifest_sha256");
            } else {
                entry["manifest_sha256"] = "0".repeat(64).into();
            }
            std::fs::write(path, lock.to_string()).unwrap();
            let catalog = listing_at(
                marketplace::REGISTRY,
                "packages/sample",
                &[(&fetched, "Unverified", capabilities)],
            );
            let mut app = page_over(directory.path(), catalog);
            let view = app.plugins_page();
            let plugin = view.plugin(id).unwrap();
            assert!(!plugin.enabled);
            assert_eq!(plugin.update.as_ref().unwrap().adds, capabilities);
            app.plugins_page_request(Request::UpdateAll);
            if !capabilities.is_empty() {
                assert!(app.plugin_page.asks.is_empty());
                app.plugins_page_request(Request::Update { plugin: id.into() });
            }
            let url = app.plugin_page.asks.keys().next().unwrap().clone();
            app.plugins_fetched(url, Ok(fetched));
            let view = app.plugins_page();
            assert_eq!(view.progress.get(id), Some(&Progress::Waiting));
            assert_eq!(view.plugin(id).unwrap().version, "0.9.0");
        }
    }

    /// A copy of the catalog, or a branch the person named, isn't the catalog.
    #[test]
    fn an_api_1_install_from_a_fork_is_not_taken_over() {
        let id = "org.example.fork";
        let fetched = from_catalog(fetched_plugin(id, "Fork", &["storage"]));
        for source in [
            "https://github.com/ada/yapfast-plugins-catalog",
            "https://github.com/6gah/yapfast-plugins-catalog-2",
        ] {
            let directory = tempfile::tempdir().unwrap();
            api_1_install(directory.path(), &fetched, source, true);
            let catalog = listing_at(
                marketplace::REGISTRY,
                "packages/sample",
                &[(&fetched, "Fork", &["storage"])],
            );
            let mut app = page_over(directory.path(), catalog);
            assert!(app.plugins_page().plugin(id).unwrap().update.is_none());
            app.plugins_page_request(Request::Update { plugin: id.into() });
            let url = app.plugin_page.asks.keys().next().expect("a fetch");
            assert!(url.starts_with(&format!("{source}#ref=")), "{url}");
            let plugins = app.state.plugins.as_mut().unwrap();
            plugins
                .install(&fetched.clone().into_package())
                .expect_err("the store keeps one source per id");
            assert_eq!(app.plugins_page().plugin(id).unwrap().source, source);
        }
    }

    /// Asks as the marketplace row does, without the fetch: the answer is the
    /// test's.
    fn asked(app: &mut Application, fetched: &installing::Fetched, ask: Ask) -> String {
        let url = format!(
            "https://codeberg.org/ada/sample@{}#{}",
            fetched.rev, fetched.id
        );
        app.plugin_page
            .progress
            .insert(ask.id().to_owned(), Progress::Fetching);
        app.plugin_page.asks.insert(url.clone(), ask);
        url
    }

    /// An install from the marketplace answers on its row: it is fetching, then
    /// its review is open, then it says Installing the moment it is confirmed
    /// (nothing is written until `Write`), then installed; the page's tab and
    /// its find state beside it are not the install's to move.
    #[test]
    fn an_install_says_where_it_is_on_its_row() {
        let fetched = fetched_plugin("org.example.alpha", "Alpha", &["storage"]);
        let (mut app, _directory) = marketplace_with(&[(&fetched, "Alpha", &["storage"])]);
        let url = asked(
            &mut app,
            &fetched,
            Ask::Install {
                id: "org.example.alpha".into(),
            },
        );
        assert_eq!(
            app.plugins_page().progress.get("org.example.alpha"),
            Some(&Progress::Fetching)
        );
        assert!(
            matches!(app.plugins_page().find, Find::Idle),
            "reading it shows nothing over the page"
        );

        app.plugins_fetched(url, Ok(fetched));
        assert!(matches!(app.plugins_page().find, Find::Review(_)));
        assert_eq!(
            app.plugins_page().progress.get("org.example.alpha"),
            Some(&Progress::Waiting)
        );

        let effects = app.plugins_page_request(Request::Confirm);
        assert!(!effects.is_empty(), "the page draws again at once");
        assert_eq!(
            app.plugins_page().progress.get("org.example.alpha"),
            Some(&Progress::Installing),
            "its row says it is installing"
        );
        assert!(
            app.plugins_page().installed.is_empty(),
            "and nothing is written before the page has said so"
        );

        app.plugins_page_request(Request::Write);
        let view = app.plugins_page();
        assert_eq!(view.installed.len(), 1);
        assert!(!view.installed[0].enabled, "it goes in off");
        assert_eq!(
            view.progress.get("org.example.alpha"),
            Some(&Progress::Installed)
        );
        assert!(matches!(view.find, Find::Idle));
    }

    /// Several installs are asked for while browsing: their reviews wait their
    /// turn, one open at a time, and cancelling one opens the next.
    #[test]
    fn reviews_asked_together_open_one_after_another() {
        let first = fetched_plugin("org.example.alpha", "Alpha", &["storage"]);
        let second = fetched_plugin("org.example.beta", "Beta", &["storage"]);
        let (mut app, _directory) = marketplace_with(&[
            (&first, "Alpha", &["storage"]),
            (&second, "Beta", &["storage"]),
        ]);
        let one = asked(
            &mut app,
            &first,
            Ask::Install {
                id: "org.example.alpha".into(),
            },
        );
        let two = asked(
            &mut app,
            &second,
            Ask::Install {
                id: "org.example.beta".into(),
            },
        );
        app.plugins_fetched(two, Ok(second));
        app.plugins_fetched(one, Ok(first));
        let Find::Review(open) = app.plugins_page().find else {
            panic!("a review is open");
        };
        assert_eq!(open.id, "org.example.beta", "the first to arrive is first");
        assert_eq!(app.plugin_page.ready.len(), 1, "the other waits");

        app.plugins_page_request(Request::Cancel);
        let view = app.plugins_page();
        let Find::Review(open) = &view.find else {
            panic!("the next review opens");
        };
        assert_eq!(open.id, "org.example.alpha");
        assert!(
            !view.progress.contains_key("org.example.beta"),
            "a cancelled one is no longer on its way"
        );
    }

    /// A run of installs from a selection: each one is checked against its
    /// listing and goes in with no review of its own, one that asks for more
    /// than its listing says is refused with the reason, and the summary
    /// counts them.
    #[test]
    fn a_selections_installs_are_checked_and_counted() {
        let honest = fetched_plugin("org.example.alpha", "Alpha", &["storage"]);
        let greedy = fetched_plugin("org.example.beta", "Beta", &["storage", "messages.read"]);
        let (mut app, _directory) = marketplace_with(&[
            (&honest, "Alpha", &["storage"]),
            (&greedy, "Beta", &["storage"]),
        ]);
        app.plugin_page.bulk = Some(BulkRun {
            reviewed: app.plugin_page.reviewed_catalog(),
            rows: ["org.example.alpha", "org.example.beta"]
                .map(|id| BulkRow {
                    id: id.into(),
                    name: id.into(),
                    state: BulkState::Fetching,
                })
                .to_vec(),
            queue: std::collections::VecDeque::new(),
            turn_on: false,
        });
        let one = asked(
            &mut app,
            &honest,
            Ask::Bulk {
                id: "org.example.alpha".into(),
            },
        );
        app.plugins_fetched(one, Ok(honest));
        assert!(
            matches!(app.plugins_page().find, Find::Idle),
            "no review of its own"
        );
        assert_eq!(app.plugins_page().installed.len(), 1);

        let two = asked(
            &mut app,
            &greedy,
            Ask::Bulk {
                id: "org.example.beta".into(),
            },
        );
        app.plugins_fetched(two, Ok(greedy));
        let bulk = app.plugins_page().bulk.expect("a summary");
        assert!(bulk.finished());
        assert_eq!(bulk.counts(), (1, 0, 1));
        let BulkState::Failed(why) = &bulk.rows[1].state else {
            panic!("the greedy one failed");
        };
        assert!(why.contains("asks for more"), "{why}");
        assert_eq!(app.plugins_page().installed.len(), 1, "it wasn't installed");

        // The summary is dismissed once, when it is over.
        app.plugins_page_request(Request::EndBulk);
        assert!(app.plugins_page().bulk.is_none());
    }

    /// Plugins that are installed already are passed over and say so, and one
    /// the marketplace doesn't list fails with that reason, with nothing
    /// fetched for either; stopping leaves the rest unstarted.
    #[test]
    fn a_selection_skips_what_is_installed_and_can_be_stopped() {
        let fetched = fetched_plugin("org.example.alpha", "Alpha", &["storage"]);
        let (mut app, _directory) = marketplace_with(&[(&fetched, "Alpha", &["storage"])]);
        let url = asked(
            &mut app,
            &fetched,
            Ask::Install {
                id: "org.example.alpha".into(),
            },
        );
        app.plugins_fetched(url, Ok(fetched));
        app.plugins_page_request(Request::Confirm);
        app.plugins_page_request(Request::Write);
        assert_eq!(app.plugins_page().installed.len(), 1);

        app.plugins_page_request(Request::InstallMany {
            plugins: vec!["org.example.alpha".into(), "org.example.gone".into()],
            turn_on: true,
        });
        let bulk = app.plugins_page().bulk.expect("a summary");
        assert_eq!(bulk.counts(), (0, 1, 1));
        assert_eq!(
            bulk.rows[0].state,
            BulkState::Skipped("already installed".into())
        );
        assert!(bulk.finished(), "nothing was left to fetch");
    }

    /// Advanced's switch: a plugin that asks for nothing risky goes in on the
    /// click and says so, one that reads messages is still reviewed, and with
    /// the switch off both are.
    #[test]
    fn skipping_the_review_is_only_for_what_asks_for_nothing_risky() {
        for (skip, capabilities, reviewed) in [
            (true, &["storage"][..], false),
            (true, &["storage", "messages.read"][..], true),
            (false, &["storage"][..], true),
        ] {
            let fetched = fetched_plugin("org.example.alpha", "Alpha", capabilities);
            let (mut app, _directory) = marketplace_with(&[(&fetched, "Alpha", capabilities)]);
            app.plugins_page_request(Request::SkipReview(skip));
            let url = asked(
                &mut app,
                &fetched,
                Ask::Install {
                    id: "org.example.alpha".into(),
                },
            );
            app.plugins_fetched(url, Ok(fetched));
            let view = app.plugins_page();
            assert_eq!(
                matches!(view.find, Find::Review(_)),
                reviewed,
                "skip {skip}, {capabilities:?}"
            );
            assert_eq!(view.installed.len(), usize::from(!reviewed));
        }
    }

    /// Install on a plugin's own page puts up no dialog, as the page listed
    /// what it can do; a manifest that asks for more than was listed, or for
    /// access marked in red, still has its review.
    #[test]
    fn installing_from_the_page_that_listed_its_access_skips_the_review() {
        let read = ["storage", "messages.read"];
        for (asks, listed, reviewed) in [
            (&read[..], &read[..], false),
            (&read[..], &["storage"][..], true),
            (&["microphone"][..], &["microphone"][..], true),
            (&["net.any"][..], &["net.any"][..], true),
        ] {
            let fetched = fetched_plugin("org.example.alpha", "Alpha", asks);
            let (mut app, _directory) = marketplace_with(&[(&fetched, "Alpha", listed)]);
            let url = asked(
                &mut app,
                &fetched,
                Ask::InstallRead {
                    id: "org.example.alpha".into(),
                    capabilities: listed.iter().map(|&cap| cap.into()).collect(),
                    network: Vec::new(),
                },
            );
            app.plugins_fetched(url, Ok(fetched));
            let view = app.plugins_page();
            assert_eq!(matches!(view.find, Find::Review(_)), reviewed, "{asks:?}");
            assert_eq!(view.installed.len(), usize::from(!reviewed), "{asks:?}");
        }
    }

    /// A plugin installed from a URL of its own, whose id the marketplace
    /// also lists from another repository, is updated from its own source:
    /// what that fetch gives is installed, not refused because its commit
    /// isn't the entry's pin. Nor does it need the marketplace open, as a
    /// URL install nobody lists doesn't.
    #[test]
    fn a_url_install_listed_elsewhere_updates_from_its_own_source() {
        let id = "org.example.alpha";
        let listed = fetched_plugin(id, "Alpha", &["storage"]);
        let (mut app, _directory) = marketplace_with(&[(&listed, "Alpha", &["storage"])]);
        let own = |rev: char| {
            let mut fetched = fetched_plugin(id, "Alpha", &["storage"]);
            fetched.source = "file:///home/ada/ports".into();
            fetched.path = "plugins/alpha".into();
            fetched.reference = "stable".into();
            fetched.rev = rev.to_string().repeat(40);
            fetched
        };
        app.state
            .plugins
            .as_mut()
            .expect("a runtime")
            .install(&own('b').into_package())
            .expect("it installs from its URL");

        for (rev, registry) in [('c', true), ('d', false)] {
            if !registry {
                app.plugin_page.registry = None;
            }
            app.plugins_page_request(Request::Update { plugin: id.into() });
            let url = app
                .plugin_page
                .asks
                .keys()
                .next()
                .cloned()
                .expect("an update on its way");
            assert_eq!(
                url, "file:///home/ada/ports#ref=stable&path=plugins/alpha",
                "it fetches its own source, not the entry's pin"
            );
            app.plugins_fetched(url, Ok(own(rev)));
            let view = app.plugins_page();
            assert_eq!(
                view.progress.get(id),
                Some(&Progress::Installed),
                "registry read: {registry}"
            );
            let installed = view.plugin(id).expect("still installed");
            assert_eq!(installed.commit, rev.to_string().repeat(40));
            assert_eq!(installed.source, "file:///home/ada/ports");
        }
    }

    #[test]
    fn expanding_file_access_needs_review_even_with_the_same_capability() {
        let id = "org.example.files";
        let mut fetched = fetched_plugin(id, "Files", &["fs.full"]);
        fetched.source = "file:///home/ada/files".into();
        let (mut app, _held) = marketplace_with(&[(&fetched, "Files", &["fs.full"])]);
        let plugins = app.state.plugins.as_mut().unwrap();
        plugins.install(&fetched.clone().into_package()).unwrap();
        let ask = || Ask::Update {
            id: id.into(),
            listed: false,
        };

        fetched.rev = "b".repeat(40);
        app.plugins_marketplace_fetched(
            ask(),
            fetched.source.clone(),
            fetched.clone(),
            &mut Vec::new(),
        );
        assert_eq!(app.plugins_page().plugin(id).unwrap().commit, fetched.rev);
        let mut manifest: serde_json::Value = serde_json::from_str(&fetched.manifest).unwrap();
        manifest["permissions"]["files"] = serde_json::json!({"write":true, "scope":"disk"});
        fetched.manifest = manifest.to_string();
        fetched.rev = "c".repeat(40);
        app.plugins_marketplace_fetched(
            ask(),
            fetched.source.clone(),
            fetched.clone(),
            &mut Vec::new(),
        );
        assert_eq!(
            app.plugins_page().progress.get(id),
            Some(&Progress::Waiting)
        );
        assert_eq!(
            app.plugins_page().plugin(id).unwrap().commit,
            "b".repeat(40)
        );
        app.plugins_page_request(Request::Confirm);
        app.plugins_page_request(Request::Write);
        assert_eq!(app.plugins_page().plugin(id).unwrap().commit, fetched.rev);
    }

    #[test]
    fn a_url_update_cannot_install_another_id_or_gain_blocking_without_review() {
        let id = "org.example.alpha";
        let mut original = fetched_plugin(id, "Alpha", &["messages.intercept"]);
        let (mut app, _directory) =
            marketplace_with(&[(&original, "Alpha", &["messages.intercept"])]);
        original.source = "file:///home/ada/ports".into();
        app.state
            .plugins
            .as_mut()
            .unwrap()
            .install(&original.clone().into_package())
            .unwrap();
        let other = fetched_plugin("org.example.other", "Other", &[]);
        let ask = || Ask::Update {
            id: id.into(),
            listed: false,
        };
        app.plugins_marketplace_fetched(ask(), original.source.clone(), other, &mut Vec::new());
        assert!(matches!(
            app.plugins_page().progress.get(id),
            Some(Progress::Failed(_))
        ));
        assert_eq!(app.plugins_page().installed.len(), 1);
        let mut changed = original;
        changed.rev = "b".repeat(40);
        let mut manifest: serde_json::Value = serde_json::from_str(&changed.manifest).unwrap();
        manifest["on_failure"] = serde_json::json!("block");
        changed.manifest = manifest.to_string();
        assert!(changed.review().blocks);
        app.plugins_marketplace_fetched(ask(), changed.source.clone(), changed, &mut Vec::new());
        assert_eq!(
            app.plugins_page().progress.get(id),
            Some(&Progress::Waiting)
        );
        assert_eq!(
            app.plugins_page().plugin(id).unwrap().commit,
            "a".repeat(40)
        );
    }

    /// A registry holding one plugin, for the page's own tests: the entries
    /// and the icons a closed page has to let go of.
    fn registry(icon: Option<Vec<u8>>) -> crate::plugins::marketplace::Catalog {
        let mut written = serde_json::json!({
            "api": 2,
            "id": "com.example.word-filter",
            "name": "Word Filter",
            "version": "1.4.0",
            "repo": "https://codeberg.org/ada/word-filter",
            "path": "",
            "rev": "a".repeat(40),
            "sha256": "0".repeat(64),
            "source": "https://codeberg.org/ada/word-filter",
            "license": "MIT"
        });
        let mut icons = Vec::new();
        if let Some(bytes) = icon {
            written["icon"] = serde_json::json!("icons/com.example.word-filter.webp");
            icons.push(("icons/com.example.word-filter.webp".to_owned(), bytes));
        }
        crate::plugins::marketplace::Catalog::read(
            marketplace::REGISTRY,
            &"a".repeat(40),
            r#"{ "api": 2, "plugins": ["com.example.word-filter"], "delisted": [] }"#,
            &[(
                "plugins/com.example.word-filter.json".to_owned(),
                written.to_string(),
            )],
            &icons,
        )
        .expect("a registry")
    }

    /// A WebP header for a 128 by 128 picture, which is what a listing's icon
    /// is measured by.
    fn webp_fixture() -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&22u32.to_le_bytes());
        bytes.extend_from_slice(b"WEBP");
        bytes.extend_from_slice(b"VP8X");
        bytes.extend_from_slice(&10u32.to_le_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&[0, 0, 0]);
        bytes.extend_from_slice(&[127, 0, 0]);
        bytes.extend_from_slice(&[127, 0, 0]);
        bytes
    }
    /// The registry as it stood when `rev` was the newest commit of `fetched`.
    fn registry_at(
        fetched: &installing::Fetched,
        rev: &str,
    ) -> crate::plugins::marketplace::Catalog {
        let id = fetched.id.to_string();
        let written = serde_json::json!({
            "api": 2, "id": id, "name": "Alpha", "version": "1.0.0",
            "repo": "https://codeberg.org/ada/sample", "path": "",
            "rev": rev,
            "sha256": crate::plugins::store::sha256(fetched.module.as_deref().unwrap_or_default()),
            "source": "https://codeberg.org/ada/sample", "license": "MIT",
            "permissions": { "capabilities": ["storage"], "network": [] }
        });
        crate::plugins::marketplace::Catalog::read(
            marketplace::REGISTRY,
            &"a".repeat(40),
            &serde_json::json!({ "api": 2, "plugins": [id], "delisted": [] }).to_string(),
            &[(format!("plugins/{id}.json"), written.to_string())],
            &[],
        )
        .expect("a registry")
    }

    /// The commits an update has asked for, as the addresses it fetches name them.
    fn asked_revs(app: &Application) -> Vec<String> {
        app.plugin_page
            .asks
            .keys()
            .filter_map(|url| url.split('@').nth(1))
            .map(|rest| rest.chars().take(1).collect())
            .collect()
    }

    /// An update goes by what the registry says now: the copy read when the page
    /// opened is read again first once it is a minute old, and the update is for
    /// the commit the new copy pins; a copy just read is used as it is.
    #[test]
    fn an_update_reads_a_stale_registry_again_first() {
        let fetched = fetched_plugin("org.example.alpha", "Alpha", &["storage"]);
        let (mut app, _directory) = marketplace_with(&[(&fetched, "Alpha", &["storage"])]);
        let old = std::time::Duration::from_secs(120);

        // Read just now: no second read, the update starts from this copy.
        app.plugin_page.read_at = Some(std::time::Instant::now());
        app.plugins_page_request(Request::Update {
            plugin: "org.example.alpha".into(),
        });
        assert!(!app.plugin_page.refreshing, "a fresh copy is used as it is");
        assert_eq!(asked_revs(&app), ["a"], "it asked for the commit it lists");
        app.plugin_page.asks.clear();
        app.plugin_page.progress.clear();

        // Two minutes old, and a newer commit published since.
        app.plugin_page.read_at = std::time::Instant::now().checked_sub(old);
        app.plugins_page_request(Request::Update {
            plugin: "org.example.alpha".into(),
        });
        assert!(app.plugin_page.refreshing, "the registry is read again");
        assert!(
            app.plugin_page.asks.is_empty(),
            "and nothing is fetched before it lands"
        );
        assert_eq!(
            app.plugins_page().progress.get("org.example.alpha"),
            Some(&Progress::Fetching),
            "the row says it is on its way"
        );
        // Update all pressed meanwhile waits on the same read.
        app.plugins_page_request(Request::UpdateAll);
        assert_eq!(app.plugin_page.after_refresh.len(), 2);

        let newer = registry_at(&fetched, &"b".repeat(40));
        let _ = app.plugins_catalog_read(Ok(Box::new(newer)));
        assert!(!app.plugin_page.refreshing);
        assert!(app.plugin_page.after_refresh.is_empty());
        assert_eq!(
            asked_revs(&app),
            ["b"],
            "the update is for the newer commit"
        );
        assert!(
            app.plugin_page.read_at.is_some_and(|at| at.elapsed() < old),
            "the new copy is a fresh one"
        );
    }

    /// A second read that fails leaves the copy the page has, and the update
    /// goes by it with a word, rather than hanging.
    #[test]
    fn a_failed_second_read_updates_from_the_copy_held() {
        let fetched = fetched_plugin("org.example.alpha", "Alpha", &["storage"]);
        let (mut app, _directory) = marketplace_with(&[(&fetched, "Alpha", &["storage"])]);
        app.plugin_page.read_at =
            std::time::Instant::now().checked_sub(std::time::Duration::from_secs(120));
        app.plugins_page_request(Request::Update {
            plugin: "org.example.alpha".into(),
        });
        assert!(app.plugin_page.refreshing);
        let _ = app.plugins_catalog_read(Err("no route".into()));
        assert!(
            matches!(app.plugin_page.catalog, Catalog::Ready(_)),
            "the list stays"
        );
        assert_eq!(asked_revs(&app), ["a"]);
        assert!(
            app.state
                .notice
                .as_deref()
                .is_some_and(|note| note.contains("read earlier"))
        );
    }

    /// The window coming back to the front reads a copy of the registry some
    /// minutes old again, and leaves a younger one.
    #[test]
    fn coming_back_to_the_page_reads_an_old_registry_again() {
        let fetched = fetched_plugin("org.example.alpha", "Alpha", &["storage"]);
        let (mut app, _directory) = marketplace_with(&[(&fetched, "Alpha", &["storage"])]);
        app.plugin_page.read_at =
            std::time::Instant::now().checked_sub(std::time::Duration::from_secs(60));
        assert!(
            app.plugins_catalog_revisit().is_empty(),
            "a minute is young"
        );
        assert!(!app.plugin_page.refreshing);
        app.plugin_page.read_at =
            std::time::Instant::now().checked_sub(std::time::Duration::from_secs(6 * 60));
        assert!(!app.plugins_catalog_revisit().is_empty());
        assert!(app.plugin_page.refreshing);
        assert!(
            matches!(app.plugin_page.catalog, Catalog::Ready(_)),
            "the list keeps its copy while it is read"
        );
    }
}
