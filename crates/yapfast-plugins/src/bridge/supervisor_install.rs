use super::*;

impl Bridge {
    /// Hands the bridge the network gate, which is what makes `http.fetch` work.
    ///
    /// The gate is the application's, because it holds the consent dialogs and
    /// the transport; the bridge only passes requests to it and answers the guest
    /// with what it decided. Every enabled plugin's declaration is given to the
    /// gate here, so a request is checked against the manifest the person
    /// reviewed rather than against what the guest claims.
    pub fn install_network(&mut self, gate: Arc<crate::network::NetworkGate>) {
        *self
            .shared
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(gate);
        let plugins: Vec<PluginId> = {
            let registry = self.shared.registry();
            registry
                .statuses()
                .into_iter()
                .filter(|(plugin, _)| registry.entry(plugin).is_some_and(|entry| entry.runs()))
                .map(|(plugin, _)| plugin)
                .collect()
        };
        for plugin in plugins {
            self.shared.declare(&plugin);
        }
    }

    /// Hands the bridge the picture store `media.get` reads, which is the
    /// application's because the store is the Discord client's disk cache.
    ///
    /// The parent never fetches a picture for a plugin: bytes come from what a
    /// conversation, a member list or a profile has already shown, which is what
    /// keeps `media.get` from being a request the network gate never saw.
    pub fn install_pictures(&mut self, pictures: Arc<dyn crate::media::Pictures>) {
        *self
            .shared
            .pictures
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(pictures);
    }

    /// Reads a plugin out of its repository for the page's Add from URL, and
    /// announces it as [`Notice::Fetched`].
    ///
    /// It takes seconds, so it runs on the application's background runtime, and
    /// the window's thread must not wait for it.
    pub fn fetch(&mut self, url: String) {
        let shared = Arc::clone(&self.shared);
        let asked = url.clone();
        let inside = (Arc::clone(&shared), url.clone());
        let task = match self.tasks().spawn(Box::pin(async move {
            let (shared, url) = inside;
            let found = tokio::task::spawn_blocking(move || crate::installing::fetch(&asked)).await;
            let result = match found {
                Ok(Ok(crate::installing::Outcome::Plugin(fetched))) => Ok(fetched),
                // A repository that holds several plugins: each is installed
                // by its own address, so say how rather than picking one.
                Ok(Ok(crate::installing::Outcome::Index { paths, .. })) => Err(format!(
                    "That repository holds several plugins; install one by its \
                         address, as …#path={}.",
                    paths.first().cloned().unwrap_or_default()
                )),
                Ok(Err(error)) => Err(error),
                Err(error) => Err(format!("the fetch didn't finish: {error}")),
            };
            shared.announce(Notice::Fetched { url, result });
        })) {
            Ok(task) => task,
            Err(error) => {
                shared.announce(Notice::Fetched {
                    url,
                    result: Err(format!("{error:#}")),
                });
                return;
            }
        };
        self.keep_fetch(task);
    }

    /// Dropping an active task would lose the notice that clears its progress.
    pub(super) fn keep_fetch(&mut self, task: Task) {
        self.fetches.retain(|prior| !prior.is_finished());
        self.fetches.push(task);
    }

    /// Reads the marketplace's registry for the page, and announces it as
    /// [`Notice::Catalog`].
    ///
    /// Like [`Bridge::fetch`], it runs on the application's background runtime,
    /// because the fetch takes seconds and the window must not wait for it.
    pub fn catalog(&mut self, url: String, refresh: bool) {
        let cache = self.data_dir.join("plugin-marketplace-v2.json");
        let shared = Arc::clone(&self.shared);
        let asked = url.clone();
        let inside = (Arc::clone(&shared), url.clone());
        let task = match self.tasks().spawn(Box::pin(async move {
            let (shared, url) = inside;
            let read = tokio::task::spawn_blocking(move || {
                crate::marketplace::load_cached(&asked, &cache, refresh)
            })
            .await;
            let result = match read {
                Ok(Ok(catalog)) => Ok(Box::new(catalog)),
                Ok(Err(error)) => Err(error),
                Err(error) => Err(format!("the marketplace wasn't read: {error}")),
            };
            shared.announce(Notice::Catalog {
                source: url,
                result,
            });
        })) {
            Ok(task) => task,
            Err(error) => {
                shared.announce(Notice::Catalog {
                    source: url,
                    result: Err(format!("{error:#}")),
                });
                return;
            }
        };
        self.keep_fetch(task);
    }

    /// Only a module verified against the store can match a marketplace pin.
    pub fn matches_module(&self, plugin: &PluginId, sha256: &str) -> bool {
        self.shared
            .registry()
            .entry(plugin)
            .and_then(|entry| entry.module.as_ref())
            .is_some_and(|module| module.sha.eq_ignore_ascii_case(sha256))
    }

    /// Writes a fetched plugin into the store, and reads the store again.
    ///
    /// The helper stays up when it is up: its instances are swapped in order,
    /// with the plugins that need this one stopped first and started again after,
    /// so an update leaves no moment in which a dependent runs against nothing.
    pub fn install(&mut self, package: &crate::store::Package) -> anyhow::Result<()> {
        let plugin = package.id.clone();
        // Local files bypass the marketplace's permission review.
        // Development folders opt in separately via load_folder.
        self.shared
            .store()
            .install_version(package, !package.source.starts_with("file://"))?;
        self.refresh(&plugin);
        Ok(())
    }

    /// Removes a plugin, and its data when `delete_data`, then reads the store
    /// again.
    ///
    /// The plugins that needed it are turned off first: a plugin left enabled
    /// over a dependency that isn't installed would be one whose every call was
    /// refused.
    pub fn uninstall(&mut self, plugin: &PluginId, delete_data: bool) -> anyhow::Result<()> {
        let stopping: Vec<PluginId> = self.shared.registry().dependents(plugin);
        {
            let mut registry = self.shared.registry_mut();
            // One guard for both: the store's lock isn't reentrant, so taking it
            // twice here would deadlock the thread that removes a plugin.
            let mut store = self.shared.store();
            for dependent in &stopping {
                if let Err(error) = registry.set_enabled(dependent, false, &store) {
                    tracing::warn!(%error, %dependent, "could not turn off a plugin that needed one being removed");
                }
            }
            store.uninstall(plugin, delete_data)?;
        }
        // What the person allowed it goes with it: the next plugin installed
        // under this id is asked again.
        if let Some(gate) = self.shared.gate() {
            gate.uninstalled(plugin);
        }
        if let Err(error) = self.shared.powerful.forget(plugin) {
            tracing::warn!(%error, %plugin, "could not forget a removed plugin's powerful answers");
        }
        self.shared.stop_serving(plugin);
        // What it drew goes with it, and nothing it still had in flight draws
        // again; the plugin and each one that needed it.
        for gone in std::iter::once(plugin).chain(&stopping) {
            self.shared.announce(Notice::SlotsGone(gone.clone()));
        }
        for dependent in &stopping {
            self.announce(dependent);
        }
        self.reload();
        Ok(())
    }

    /// Goes back to the version an install replaced.
    pub fn roll_back(&mut self, plugin: &PluginId) -> anyhow::Result<()> {
        {
            let mut store = self.shared.store();
            store.roll_back(plugin)?;
        }
        self.refresh(plugin);
        Ok(())
    }
}
