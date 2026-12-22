use super::*;

/// What the plugin's page shows of its local endpoint: where it listens and
/// the token an app sends to reach it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EndpointView {
    pub port: u16,
    pub token: String,
}

impl Bridge {
    /// Whether the switch in Advanced lets any plugin use a powerful
    /// capability.
    pub fn powerful_enabled(&self) -> bool {
        self.shared.powerful.enabled()
    }

    /// Turning the switch off closes both outgoing connections and listeners.
    pub fn set_powerful_enabled(&mut self, enabled: bool) -> anyhow::Result<()> {
        let saved = self.shared.powerful.set_enabled(enabled);
        if !enabled {
            self.shared
                .sockets
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            self.shared
                .endpoints
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
            self.shared
                .answers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clear();
        }
        saved
    }

    /// What the person pasted into a sign-in's dialog, for a service whose
    /// own server gives the token back.
    pub fn sign_in_pasted(&self, plugin: &PluginId, text: &str) -> anyhow::Result<()> {
        self.shared.oauth_returns.pasted(plugin.as_str(), text)
    }

    /// A `yapfast://plugin-oauth/<plugin>` link's query, which carries the
    /// token a service's server handed back and the sign-in's state.
    pub fn sign_in_link(&self, plugin: &PluginId, query: &str) -> anyhow::Result<()> {
        self.shared.oauth_returns.link(plugin.as_str(), query)
    }

    /// Keeps the copy of a file the person picked for a plugin's `files.open`
    /// as a body of that plugin's, and gives its number.
    pub fn keep_opened(&self, plugin: &PluginId, path: std::path::PathBuf, bytes: u64) -> u64 {
        self.shared.keep_opened(plugin, path, bytes)
    }

    /// The person closed a sign-in's dialog before it finished.
    pub fn sign_in_closed(&self, plugin: &PluginId) {
        self.shared.oauth_returns.cancel(plugin.as_str());
    }

    /// The person answered a powerful capability's first-use dialog: `folder`
    /// is the one they picked for `fs.folder`. A no is kept for this session
    /// only, as the question that is no longer on screen; the plugin's next
    /// use asks again.
    pub fn answer_powerful(
        &mut self,
        plugin: &PluginId,
        capability: Capability,
        allow: bool,
        folder: Option<PathBuf>,
    ) -> anyhow::Result<()> {
        let asked = self
            .shared
            .powerful_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(plugin.clone(), capability));
        let kept = if allow {
            self.shared
                .allow_powerful(plugin, capability, folder, asked)
        } else {
            Ok(())
        };
        // The calls that waited on the question go ahead now, or are told no,
        // whether or not the answer could be kept.
        self.send(Request::PowerfulAnswered {
            plugin: plugin.clone(),
            capability,
            allow: allow && kept.is_ok(),
        });
        kept
    }

    /// Takes one powerful capability back: the next use asks again, and an
    /// endpoint stops at once.
    pub fn revoke_powerful(
        &mut self,
        plugin: &PluginId,
        capability: Capability,
    ) -> anyhow::Result<()> {
        self.shared.powerful.revoke(plugin, capability)?;
        if matches!(capability, Capability::NetListen | Capability::NetSocket) {
            self.shared.stop_serving(plugin);
        }
        Ok(())
    }

    /// What an installed plugin's manifest declares it may do.
    pub fn permissions(
        &self,
        plugin: &PluginId,
    ) -> Option<yapfast_plugin_api::capability::Permissions> {
        self.shared
            .registry()
            .entry(plugin)
            .map(|entry| entry.manifest.permissions.clone())
    }

    /// An update needs review if it expands access or we can't verify prior consent.
    pub fn expands_access(
        &self,
        plugin: &PluginId,
        next: &yapfast_plugin_api::capability::Permissions,
    ) -> bool {
        self.shared
            .registry()
            .accepted_permissions(plugin)
            .is_none_or(|old| crate::powerful::expands(old, next))
    }

    /// What the person allowed one plugin of the powerful tier.
    pub fn powerful_granted(&self, plugin: &PluginId) -> crate::powerful::Granted {
        let mut granted = self.shared.powerful.granted(plugin);
        if let Some(permissions) = self.permissions(plugin) {
            for capability in permissions.powerful() {
                if !granted.covers(capability, &permissions) {
                    granted.allowed.remove(capability.as_str());
                }
            }
        }
        granted
    }

    /// The plugin's local endpoint, while it serves.
    pub fn endpoint(&self, plugin: &PluginId) -> Option<EndpointView> {
        let port = self
            .shared
            .endpoints
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(plugin)
            .map(|endpoint| endpoint.port)?;
        let token = self.shared.powerful.granted(plugin).token?;
        Some(EndpointView { port, token })
    }
}

impl Shared {
    pub(super) fn allow_powerful(
        &self,
        plugin: &PluginId,
        capability: Capability,
        folder: Option<PathBuf>,
        asked: Option<crate::powerful::Scope>,
    ) -> anyhow::Result<()> {
        let registry = self.registry();
        let entry = registry
            .entry(plugin)
            .ok_or_else(|| anyhow::anyhow!("{plugin} isn't installed"))?;
        let permissions = &entry.manifest.permissions;
        anyhow::ensure!(
            permissions.allows(capability)
                && asked == Some(crate::powerful::Scope::requested(capability, permissions)),
            "The plugin's permissions changed. Review the new request before allowing it."
        );
        self.powerful.allow(plugin, capability, folder, permissions)
    }

    /// Stops a plugin's endpoint and lets go of the requests it held, and
    /// closes its connections: everything of the network it holds open.
    pub(super) fn stop_serving(&self, plugin: &PluginId) {
        let closed = self
            .sockets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(plugin);
        drop(closed);
        // Its calls waiting on a powerful question have no instance to go
        // back to.
        self.powerful_waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(owner, ..)| owner != plugin);
        self.endpoints
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(plugin);
        self.answers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(owner, _), _| owner != plugin);
    }
}
