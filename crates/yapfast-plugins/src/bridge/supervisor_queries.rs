use super::*;

impl Bridge {
    /// Reads the store and the enabled manifests; starts nothing.
    ///
    /// `world` is the application's state as it publishes it, which is where a
    /// guest's reads are answered from: `app.version`, among them, is the
    /// version of the program that is running, which only the application knows.
    pub fn open(
        data_dir: &Path,
        wake: Arc<dyn Fn(Notice) + Send + Sync>,
        host: Host,
        world: Arc<dyn World>,
    ) -> anyhow::Result<Self> {
        let store = Store::open(data_dir)?;
        let registry = Registry::load(&store);
        // What the person allows the helper, from the last run: every helper
        // is told the pair right after its `Ready`.
        let limits = crate::budget::load(store.root());
        let powerful = Arc::new(crate::powerful::Powerful::load(store.root()));
        let shared = Arc::new(Shared {
            registry: RwLock::new(registry),
            store: Mutex::new(store),
            enabled: AtomicBool::new(false),
            wanted: AtomicU64::new(0),
            intercepts: AtomicBool::new(false),
            decorates: AtomicBool::new(false),
            decorates_members: AtomicBool::new(false),
            identifies: AtomicBool::new(false),
            retains: AtomicBool::new(false),
            colours_code: AtomicBool::new(false),
            decorated: Mutex::new(decorate_cache::DecorateCache::default()),
            powerful,
            powerful_asked: Mutex::new(BTreeSet::new()),
            endpoints: Mutex::new(BTreeMap::new()),
            sockets: Mutex::new(BTreeMap::new()),
            powerful_waiting: Mutex::new(Vec::new()),
            next_socket: AtomicU64::new(1),
            answers: Mutex::new(BTreeMap::new()),
            agent_sends: Mutex::new(BTreeMap::new()),
            gestures: crate::permissions::Gestures::default(),
            startup_opens: Mutex::new((Instant::now(), Vec::new())),
            sent_through: crate::permissions::Gestures::default(),
            sends: Mutex::new(BTreeMap::new()),
            alerts: Mutex::new(BTreeMap::new()),
            off: Mutex::new(None),
            gate: Mutex::new(None),
            pictures: Mutex::new(None),
            held: Mutex::new(BTreeMap::new()),
            // Asked once: a file beside the app doesn't appear while it runs.
            helper_installed: spawn::program().is_ok(),
            helper: AtomicU32::new(0),
            sandbox: std::sync::atomic::AtomicU8::new(0),
            sandbox_report: Mutex::new(String::new()),
            limits: Mutex::new(limits),
            world,
            uploads: Mutex::new(crate::uploads::Uploads::new(
                data_dir.join("plugins-attach").join("uploads"),
            )),
            toasts: Mutex::new(BTreeMap::new()),
            next_toast: AtomicU64::new(0),
            bodies: Mutex::new(BTreeMap::new()),
            overlay_waiting: Mutex::new(BTreeMap::new()),
            silenced: Mutex::new(std::collections::BTreeSet::new()),
            overlay_pictures: Mutex::new(BTreeMap::new()),
            runtime_sounds: Mutex::new(BTreeMap::new()),
            next_body: AtomicU64::new(0),
            oauth_returns: crate::oauth::Returns::default(),
            usage: Mutex::default(),
            rates: Mutex::default(),
            wake,
        });
        shared.publish();
        Ok(Bridge {
            data_dir: data_dir.to_owned(),
            host,
            fetches: Vec::new(),
            shared,
            supervisor: None,
            closing: None,
            page_cache: Mutex::default(),
            next_send: 0,
            decorate_asked: std::collections::HashMap::new(),
            decorate_generation: std::collections::HashMap::new(),
            dev_folders: BTreeMap::new(),
        })
    }

    /// The plugins on now, by id, with their names: what safe mode writes
    /// down for the next start (`crate::safe_mode`).
    pub fn on_named(&self) -> std::collections::BTreeMap<String, String> {
        let registry = self.shared.registry();
        registry
            .enabled_ids()
            .map(|id| {
                let name = registry
                    .entry(id)
                    .map(|entry| entry.manifest.name.clone())
                    .unwrap_or_default();
                (id.to_string(), name)
            })
            .collect()
    }

    /// Whether any plugin is enabled. The tap points test this first, so it
    /// reads a flag rather than the registry.
    pub fn enabled(&self) -> bool {
        self.shared.enabled.load(Ordering::Relaxed)
    }

    /// Whether an enabled plugin intercepts outgoing messages, which is what
    /// makes the send path build a draft at all.
    pub fn intercepts_sends(&self) -> bool {
        self.shared.intercepts.load(Ordering::Relaxed)
    }

    /// Whether an enabled plugin draws under messages. A row that isn't on
    /// screen for anyone costs one load of this and nothing else.
    pub fn decorates(&self) -> bool {
        self.shared.decorates.load(Ordering::Relaxed)
    }

    /// Whether an enabled plugin badges people in the member list. A list that
    /// nobody badged costs one load of this and nothing else.
    pub fn decorates_members(&self) -> bool {
        self.shared.decorates_members.load(Ordering::Relaxed)
    }

    /// How many plugins badge people in the member list: a person the list has
    /// heard from every one of them about isn't asked about again.
    pub fn member_decorator_count(&self) -> usize {
        self.shared.registry().member_decorator_count()
    }

    /// Whether an enabled plugin says how people look. One answer serves every
    /// row that person wrote, so this is asked once per person and not per row.
    pub fn identifies(&self) -> bool {
        self.shared.identifies.load(Ordering::Relaxed)
    }

    /// Asks every plugin that says how people look about each of these people.
    ///
    /// The callers ask about the people on screen whose answer is missing or
    /// stale, never about every row: one pair is one answer, and the parent
    /// keeps it. A plugin is asked in the chain's order, so which answer wins is
    /// the chain's order too and not the order two answers arrive in.
    pub fn ask_identities(&mut self, people: &[yapfast_plugin_api::identity::IdentityRequest]) {
        let (plugins, scopes) = {
            let registry = self.shared.registry();
            let scopes = registry.scopes().any().then(|| registry.scopes().clone());
            (registry.identities(), scopes)
        };
        if plugins.is_empty() || people.is_empty() {
            return;
        }
        for request in people.iter().take(MAX_IDENTITIES) {
            // A person shown outside any server is shown in DMs.
            let place = crate::scopes::Place::of_server(request.server.as_deref());
            for plugin in &plugins {
                if scopes
                    .as_ref()
                    .is_some_and(|scopes| !scopes.allows(plugin, &place))
                {
                    continue;
                }
                self.send(Request::Identity {
                    plugin: plugin.clone(),
                    request: request.clone(),
                });
            }
        }
    }

    /// Whether an enabled plugin keeps deleted messages visible. The timeline
    /// asks once per arriving timeline, and merges nothing when nobody does.
    pub fn retains(&self) -> bool {
        self.shared.retains.load(Ordering::Relaxed)
    }

    /// Whether an enabled plugin colours code blocks. A row reads its markdown
    /// for fences only when one does.
    pub fn colours_code(&self) -> bool {
        self.shared.colours_code.load(Ordering::Relaxed)
    }

    /// Asks every plugin that colours code blocks about each of these blocks.
    ///
    /// Only the blocks of the messages on screen are asked about, and the
    /// application asks about none of the blocks it already has an answer for:
    /// a block is named by its own content hash, so the same snippet twice is
    /// one question.
    pub fn ask_code_blocks(
        &mut self,
        blocks: &[yapfast_plugin_api::code::CodeBlockRequest],
        room: &str,
    ) {
        let plugins = {
            let registry = self.shared.registry();
            let place = crate::scopes::Place::of_room(room);
            let mut plugins = registry.code_colourers();
            plugins.retain(|plugin| registry.scopes().allows(plugin, &place));
            plugins
        };
        if plugins.is_empty() || blocks.is_empty() {
            return;
        }
        for request in blocks.iter().take(MAX_CODE_BLOCKS) {
            for plugin in &plugins {
                self.send(Request::CodeBlock {
                    plugin: plugin.clone(),
                    request: request.clone(),
                });
            }
        }
    }

    /// Whether anything subscribed to this kind of event.
    ///
    /// The summary's mask is kept as one number for exactly this: a tap asks
    /// before it writes a payload, so an event nobody wants costs one load.
    pub fn subscribes(&self, kind: EventKind) -> bool {
        self.shared.wanted.load(Ordering::Relaxed) & Subscriptions::bit(kind) != 0
    }

    /// The commands the enabled plugins declare, for the composer's parser.
    pub fn commands(&self) -> Vec<(PluginId, CommandDecl)> {
        self.shared.registry().commands()
    }
}
