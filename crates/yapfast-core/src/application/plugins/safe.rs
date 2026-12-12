//! Safe mode, from the application's side: what a start makes of a session
//! that didn't close properly, the question it asks about it, and "Turn all
//! plugins off" with its way back (`crate::plugins::safe_mode` keeps the
//! records and the lock file's part).
//!
//! A start reads the newest record a dead session left before anything opens
//! the plugin store. When the evidence names a plugin, the plugins that were
//! on are held off in the lock file until the person answers, so a plugin that
//! takes Yapfast down as it starts can't do it again before the question is
//! read; with no evidence, they start as usual and the question offers them
//! all off. The question stays in the lock file until it's answered, a second
//! crash included. `--no-plugins` reads and changes none of it.

use std::path::{Path, PathBuf};

use yapfast_plugin_api::PluginId;
use yapfast_plugin_api::message::PluginStatus;

use super::super::{Application, Effect as AppEffect};
use super::{Effect, News};
use crate::plugins::safe_mode::{self, AllOff, Kept};
use crate::plugins::state::Notice;
use crate::plugins::store::Store;

/// What safe mode holds for this run.
#[derive(Default)]
pub struct SafeState {
    /// The data directory the plugin store is in, once the system opened.
    pub(super) dir: Option<PathBuf>,
    /// Whether this run read what the last one left; once a run.
    looked: bool,
    /// The question and the remembered set, as the lock file has them.
    kept: Kept,
}

/// The person's answer to "Yapfast didn't close properly".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrashAnswer {
    /// Turn the plugin the evidence names off, and the rest back on.
    TurnOff,
    /// Turn every plugin off, remembering which were on for "Turn them back
    /// on" on the Plugins page.
    AllOff,
    /// Keep them: the ones held off start again.
    Keep,
}

impl Application {
    /// Reads what the last session left, once a run, before the plugin store
    /// opens: the question for the person, and the plugins held off until
    /// they answer it when a plugin is named.
    pub(super) fn plugins_safe_start(&mut self, data_dir: &Path) {
        if self.plugin_safe.looked {
            return;
        }
        self.plugin_safe.looked = true;
        self.plugin_safe.dir = Some(data_dir.to_owned());
        let Ok(store) = Store::open(data_dir) else {
            return;
        };
        let mut kept = store.safe_mode();
        if let Some(record) = safe_mode::previous(store.root())
            && let Some(mut crash) = record.blame()
        {
            tracing::warn!(
                plugin = crash.plugin.as_deref().unwrap_or("none"),
                why = ?crash.why,
                "the last session didn't close properly"
            );
            if crash.plugin.is_some() {
                let on: Vec<String> = record.on.keys().cloned().collect();
                match store.hold_off(&on) {
                    Ok(held) => crash.paused = held,
                    Err(error) => {
                        tracing::warn!(%error, "could not hold the plugins off after a crash");
                    }
                }
            }
            // An older question nobody answered keeps what it held off.
            if let Some(older) = kept.crash.take() {
                for plugin in older.paused {
                    if !crash.paused.contains(&plugin) {
                        crash.paused.push(plugin);
                    }
                }
            }
            kept.crash = Some(crash);
            if let Err(error) = store.set_safe_mode(&kept) {
                tracing::warn!(%error, "could not keep the question about the last session");
            }
        }
        self.state.plugin_crash.clone_from(&kept.crash);
        self.plugin_safe.kept = kept;
    }

    /// Starts this run's record, once the plugin system is open.
    pub(super) fn plugins_safe_begin(&mut self, data_dir: &Path) {
        if let Some(plugins) = self.state.plugins.as_mut()
            && plugins.session().is_none()
        {
            let root = Store::open(data_dir).map_or_else(
                |_| data_dir.join("plugins"),
                |store| store.root().to_owned(),
            );
            plugins.begin_session(&root);
        }
    }

    /// Applies what the plugin system sent, as [`Self::plugins_news`] does,
    /// with the run's record told which plugin's answer the window is
    /// handling, and which plugins the helper reported failing.
    pub(in crate::application) fn plugins_news_watched(&mut self, news: News) -> Vec<AppEffect> {
        let session = self
            .state
            .plugins
            .as_ref()
            .and_then(|plugins| plugins.session().cloned());
        let Some(session) = session else {
            return self.plugins_news(news);
        };
        let plugin = match &news {
            News::Notice(notice) => notice.plugin().map(str::to_owned),
            _ => None,
        };
        if let News::Notice(Notice::Status {
            plugin,
            status: PluginStatus::Faulted { .. } | PluginStatus::Suspended { .. },
        }) = &news
        {
            let name = self
                .state
                .plugins
                .as_ref()
                .and_then(|plugins| plugins.name(plugin))
                .unwrap_or_default();
            session.faulted(plugin.as_str(), &name);
        }
        let _handling = plugin.as_deref().map(|plugin| session.handling(plugin));
        self.plugins_news(news)
    }

    /// The person answered the question about the last session.
    pub(super) fn plugins_crash_answer(&mut self, answer: CrashAnswer) -> Vec<AppEffect> {
        self.state.plugin_crash = None;
        let Some(crash) = self.plugin_safe.kept.crash.take() else {
            return Vec::new();
        };
        let named = crash
            .plugin
            .as_deref()
            .and_then(|plugin| PluginId::parse(plugin).ok());
        let paused: Vec<PluginId> = crash
            .paused
            .iter()
            .filter_map(|plugin| PluginId::parse(plugin).ok())
            .collect();
        let mut effects = Vec::new();
        match answer {
            CrashAnswer::Keep => {
                for plugin in paused {
                    effects.extend(self.plugins_set_enabled(plugin, true));
                }
            }
            CrashAnswer::TurnOff => {
                for plugin in paused {
                    if Some(&plugin) != named.as_ref() {
                        effects.extend(self.plugins_set_enabled(plugin, true));
                    }
                }
                // Nothing was held off: it is still running, until now.
                if let Some(named) = named
                    && self.plugin_on(&named)
                {
                    effects.extend(self.plugins_set_enabled(named, false));
                }
            }
            CrashAnswer::AllOff => {
                if paused.is_empty() {
                    return self.plugins_turn_all_off();
                }
                self.plugin_safe.kept.all_off = Some(AllOff::with(
                    self.plugin_safe.kept.all_off.as_ref(),
                    crash.paused,
                ));
            }
        }
        self.plugins_safe_save();
        effects.push(AppEffect::Plugin(Effect::Page));
        effects.extend(self.plugins_interface_moved());
        effects
    }

    /// Turns every plugin off and remembers which were on, added to what an
    /// earlier press remembered.
    pub(super) fn plugins_turn_all_off(&mut self) -> Vec<AppEffect> {
        let on: Vec<String> = self
            .state
            .plugins
            .as_ref()
            .map(|plugins| plugins.on_named().into_keys().collect())
            .unwrap_or_default();
        let mut effects = Vec::new();
        for plugin in &on {
            if let Ok(id) = PluginId::parse(plugin)
                && self.plugin_on(&id)
            {
                effects.extend(self.plugins_set_enabled(id, false));
            }
        }
        if !on.is_empty() {
            self.plugin_safe.kept.all_off =
                Some(AllOff::with(self.plugin_safe.kept.all_off.as_ref(), on));
        }
        // Turning them all off answers the question about the last session.
        self.plugin_safe.kept.crash = None;
        self.state.plugin_crash = None;
        self.plugins_safe_save();
        effects.push(AppEffect::Plugin(Effect::Page));
        effects.extend(self.plugins_interface_moved());
        effects
    }

    /// Restores what "Turn all plugins off" remembered: exactly those on,
    /// the rest off. One that was uninstalled since stays uninstalled.
    pub(super) fn plugins_turn_back_on(&mut self) -> Vec<AppEffect> {
        let Some(remembered) = self.plugin_safe.kept.all_off.take() else {
            return Vec::new();
        };
        let installed: Vec<PluginId> = self
            .state
            .plugins
            .as_ref()
            .map(|plugins| {
                plugins
                    .statuses()
                    .into_iter()
                    .map(|(plugin, _)| plugin)
                    .collect()
            })
            .unwrap_or_default();
        let mut effects = Vec::new();
        // Off first, so a plugin turned on next never meets one that was to go.
        for plugin in &installed {
            if !remembered
                .plugins
                .iter()
                .any(|kept| kept == plugin.as_str())
                && self.plugin_on(plugin)
            {
                effects.extend(self.plugins_set_enabled(plugin.clone(), false));
            }
        }
        for plugin in &installed {
            if remembered
                .plugins
                .iter()
                .any(|kept| kept == plugin.as_str())
                && !self.plugin_on(plugin)
            {
                effects.extend(self.plugins_set_enabled(plugin.clone(), true));
            }
        }
        self.plugins_safe_save();
        effects.push(AppEffect::Plugin(Effect::Page));
        effects.extend(self.plugins_interface_moved());
        effects
    }

    /// What "Turn them back on" would restore, for the page.
    pub(super) fn plugins_all_off(&self) -> Vec<String> {
        self.plugin_safe
            .kept
            .all_off
            .as_ref()
            .map(|all_off| all_off.plugins.clone())
            .unwrap_or_default()
    }

    fn plugin_on(&self, plugin: &PluginId) -> bool {
        self.state
            .plugins
            .as_ref()
            .is_some_and(|plugins| plugins.on_named().contains_key(plugin.as_str()))
    }

    /// Writes the question and the remembered set back to the lock file.
    fn plugins_safe_save(&self) {
        let Some(dir) = self.plugin_safe.dir.as_deref() else {
            return;
        };
        let saved = Store::open(dir).and_then(|store| store.set_safe_mode(&self.plugin_safe.kept));
        if let Err(error) = saved {
            tracing::warn!(%error, "could not write what safe mode remembers");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::page::Request;
    use crate::plugins::safe_mode::{Record, Why};
    use crate::plugins::store::Package;
    use std::collections::BTreeMap;

    /// Installs a plugin with a setting into `directory`'s store, on or off.
    fn install(directory: &Path, id: &str, name: &str, enabled: bool) {
        let manifest = format!(
            r#"{{
            "api": 1, "id": "{id}", "name": "{name}", "version": "0.1.0",
            "wasm": "plugin.wasm", "limits": {{ "memory_pages": 64 }},
            "permissions": {{ "capabilities": [], "network": [] }}
        }}"#
        );
        let module = std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testing/plugins/bad_answer.wasm"),
        )
        .expect("a module");
        let mut store = Store::open(directory).expect("a store");
        let plugin = PluginId::parse(id).expect("a plugin id");
        store
            .install(&Package {
                id: plugin.clone(),
                source: String::new(),
                path: String::new(),
                reference: String::new(),
                rev: "0".repeat(40),
                manifest,
                module,
                icon: None,
                assets: Vec::new(),
            })
            .expect("it installs");
        store.set_enabled(&plugin, enabled).expect("switched");
    }

    fn open(directory: &Path) -> Application {
        let mut app = Application::default();
        let (events, _received) = tokio::sync::mpsc::unbounded_channel();
        app.open_plugins(directory, "0.3.0", events);
        app
    }

    fn on(app: &Application) -> Vec<String> {
        app.state
            .plugins
            .as_ref()
            .map(|plugins| plugins.on_named().into_keys().collect())
            .unwrap_or_default()
    }

    /// Leaves `record` in the store's sessions folder as a session that died
    /// would: a record with no lock held.
    fn died(directory: &Path, record: &Record) {
        let sessions = directory.join("plugins").join(safe_mode::SESSIONS);
        std::fs::create_dir_all(&sessions).expect("folder");
        std::fs::write(
            sessions.join("99-1.json"),
            serde_json::to_vec(record).expect("JSON"),
        )
        .expect("a record");
    }

    fn named(plugins: &[(&str, &str)]) -> BTreeMap<String, String> {
        plugins
            .iter()
            .map(|(id, name)| ((*id).to_owned(), (*name).to_owned()))
            .collect()
    }

    #[test]
    fn a_clean_start_asks_nothing_and_records_what_is_on() {
        let directory = tempfile::tempdir().expect("a data directory");
        install(directory.path(), "local.one", "One", true);
        let app = open(directory.path());
        assert_eq!(app.state.plugin_crash, None);
        let session = app
            .state
            .plugins
            .as_ref()
            .and_then(|plugins| plugins.session())
            .expect("a record");
        assert_eq!(session.record().on, named(&[("local.one", "One")]));
        assert!(session.path().exists(), "written while a plugin is on");
    }

    #[test]
    fn a_crash_with_a_named_plugin_holds_the_plugins_off_until_answered() {
        let directory = tempfile::tempdir().expect("a data directory");
        install(directory.path(), "local.one", "One", true);
        install(directory.path(), "local.two", "Two", true);
        died(
            directory.path(),
            &Record {
                on: named(&[("local.one", "One"), ("local.two", "Two")]),
                changed: vec![safe_mode::Change {
                    plugin: "local.two".into(),
                    name: "Two".into(),
                    how: safe_mode::How::TurnedOn,
                    at: 1,
                }],
                ..Record::default()
            },
        );
        let app = open(directory.path());
        let crash = app.state.plugin_crash.clone().expect("asked");
        assert_eq!(crash.plugin.as_deref(), Some("local.two"));
        assert_eq!(crash.why, Some(Why::TurnedOn));
        assert_eq!(crash.paused.len(), 2, "both held off");
        assert!(on(&app).is_empty(), "nothing runs before the answer");

        // A second start before anyone answered asks again.
        drop(app);
        let mut app = open(directory.path());
        assert_eq!(
            app.state
                .plugin_crash
                .as_ref()
                .map(|crash| crash.paused.len()),
            Some(2),
            "the question outlives a restart"
        );

        app.plugins_crash_answer(CrashAnswer::TurnOff);
        assert_eq!(
            on(&app),
            vec!["local.one".to_owned()],
            "all but the named one"
        );
        assert_eq!(app.state.plugin_crash, None);
        assert_eq!(
            Store::open(directory.path()).expect("store").safe_mode(),
            Kept::default()
        );
        drop(app);
        let app = open(directory.path());
        assert_eq!(app.state.plugin_crash, None, "answered for good");
        assert_eq!(on(&app), vec!["local.one".to_owned()]);
    }

    #[test]
    fn keep_them_starts_what_was_held_and_all_off_remembers_it() {
        let directory = tempfile::tempdir().expect("a data directory");
        install(directory.path(), "local.one", "One", true);
        let record = Record {
            on: named(&[("local.one", "One")]),
            hung: Some(safe_mode::Hang {
                plugin: "local.one".into(),
                name: "One".into(),
                seconds: 9,
            }),
            ..Record::default()
        };
        died(directory.path(), &record);
        let mut app = open(directory.path());
        assert!(on(&app).is_empty(), "held");
        app.plugins_crash_answer(CrashAnswer::Keep);
        assert_eq!(on(&app), vec!["local.one".to_owned()], "kept");

        drop(app);
        died(directory.path(), &record);
        let mut app = open(directory.path());
        app.plugins_crash_answer(CrashAnswer::AllOff);
        assert!(on(&app).is_empty(), "all off");
        assert_eq!(app.plugins_page().all_off, vec!["local.one".to_owned()]);
        app.plugins_page_request(Request::TurnBackOn);
        assert_eq!(on(&app), vec!["local.one".to_owned()], "and back");
    }

    #[test]
    fn a_crash_with_no_evidence_starts_the_plugins_and_offers_them_all_off() {
        let directory = tempfile::tempdir().expect("a data directory");
        install(directory.path(), "local.one", "One", true);
        died(
            directory.path(),
            &Record {
                on: named(&[("local.one", "One")]),
                ..Record::default()
            },
        );
        let mut app = open(directory.path());
        let crash = app.state.plugin_crash.clone().expect("asked");
        assert_eq!(crash.plugin, None, "nobody named");
        assert!(crash.paused.is_empty(), "nothing held");
        assert_eq!(on(&app), vec!["local.one".to_owned()], "running");
        app.plugins_crash_answer(CrashAnswer::AllOff);
        assert!(on(&app).is_empty());
        assert_eq!(app.plugins_page().all_off, vec!["local.one".to_owned()]);
    }

    #[test]
    fn a_crash_with_no_plugin_on_asks_nothing() {
        let directory = tempfile::tempdir().expect("a data directory");
        install(directory.path(), "local.one", "One", false);
        died(directory.path(), &Record::default());
        let app = open(directory.path());
        assert_eq!(app.state.plugin_crash, None);
        assert!(
            !directory
                .path()
                .join("plugins")
                .join(safe_mode::SESSIONS)
                .exists(),
            "the dead record is read once and goes"
        );
    }

    #[test]
    fn all_off_and_back_on_restores_exactly_the_set_that_was_on() {
        let directory = tempfile::tempdir().expect("a data directory");
        install(directory.path(), "local.one", "One", true);
        install(directory.path(), "local.two", "Two", true);
        install(directory.path(), "local.three", "Three", false);
        let mut app = open(directory.path());
        app.plugins_page_request(Request::TurnAllOff);
        assert!(on(&app).is_empty(), "every plugin off");
        let remembered = vec!["local.one".to_owned(), "local.two".to_owned()];
        assert_eq!(app.plugins_page().all_off, remembered);
        assert_eq!(
            Store::open(directory.path())
                .expect("store")
                .safe_mode()
                .all_off
                .map(|all_off| all_off.plugins),
            Some(remembered.clone()),
            "kept in the lock file"
        );
        // Kept across a restart, whatever was turned on in between.
        drop(app);
        let mut app = open(directory.path());
        app.plugins_page_request(Request::SetEnabled {
            plugin: "local.three".into(),
            enabled: true,
        });
        app.plugins_page_request(Request::TurnBackOn);
        assert_eq!(on(&app), remembered, "exactly the set that was on");
        assert!(app.plugins_page().all_off.is_empty(), "and forgotten");
        let lock =
            std::fs::read_to_string(directory.path().join("plugins/lock.json")).expect("the lock");
        assert!(!lock.contains("safe_mode"), "nothing left in the lock file");
    }

    #[test]
    fn the_record_follows_what_this_run_turns_on() {
        let directory = tempfile::tempdir().expect("a data directory");
        install(directory.path(), "local.one", "One", false);
        let mut app = open(directory.path());
        let session = app
            .state
            .plugins
            .as_ref()
            .and_then(|plugins| plugins.session().cloned())
            .expect("a record");
        assert!(!session.path().exists(), "nothing on: nothing written");
        app.plugins_page_request(Request::SetEnabled {
            plugin: "local.one".into(),
            enabled: true,
        });
        let record = session.record();
        assert_eq!(record.on, named(&[("local.one", "One")]));
        assert_eq!(
            record.changed.last().map(|change| change.how),
            Some(safe_mode::How::TurnedOn)
        );
        assert!(session.path().exists());
        // The process dies here: what a start after it would say.
        let crash = record.blame().expect("asked");
        assert_eq!(crash.sentence(), "The last plugin you turned on was One.");
        // Closed on purpose: nothing is left for a later start.
        drop(session);
        drop(app);
        assert_eq!(safe_mode::previous(&directory.path().join("plugins")), None);
    }

    #[test]
    fn a_fault_the_helper_reports_is_written_down() {
        let directory = tempfile::tempdir().expect("a data directory");
        install(directory.path(), "local.one", "One", true);
        let mut app = open(directory.path());
        let session = app
            .state
            .plugins
            .as_ref()
            .and_then(|plugins| plugins.session().cloned())
            .expect("a record");
        let plugin = PluginId::parse("local.one").expect("an id");
        // A fault the helper reports is evidence too.
        app.plugins_news_watched(News::Notice(Notice::Status {
            plugin,
            status: PluginStatus::Faulted {
                reason: "trapped".into(),
                memory_pages: 0,
            },
        }));
        assert_eq!(
            session
                .record()
                .faulted
                .first()
                .map(|fault| fault.name.as_str()),
            Some("One")
        );
        session.end();
    }
}
