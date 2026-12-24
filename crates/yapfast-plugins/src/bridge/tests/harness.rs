use super::*;

pub(super) fn id(text: &str) -> PluginId {
    PluginId::parse(text).expect("a plugin id")
}

pub(super) fn event(kind: EventKind, body: &str) -> EventEnvelope {
    EventEnvelope {
        kind,
        network: Network::Discord,
        at: 1,
        room: Some("room-1".to_owned()),
        author: Some("person-1".to_owned()),
        own: false,
        payload: serde_json::json!({ "body": body }),
    }
}

/// A session around a process that does nothing, with the frames it writes
/// and the frames it would read held by the test.
pub(super) fn session_stub() -> (
    Session,
    std::sync::mpsc::Receiver<Frame>,
    tokio::sync::mpsc::UnboundedSender<Inbound>,
) {
    let child = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("a process that exits");
    let (writer, written) = std::sync::mpsc::channel();
    let (frames, inbound) = tokio::sync::mpsc::unbounded_channel();
    (
        Session {
            child: child.into(),
            job: spawn::Job::none(),
            writer,
            inbound,
            reader: None,
            next_id: 0,
            call_base: 0,
            pending: BTreeMap::new(),
            loaded: BTreeSet::new(),
            active: BTreeSet::new(),
            batches: BTreeMap::new(),
            painting: Painting::default(),
            timers: BTreeMap::new(),
            watchers: BTreeMap::new(),
            dialog_dismissed: BTreeMap::new(),
            queued: VecDeque::new(),
            handoff: BTreeMap::new(),
            swap: None,
            held: Vec::new(),
            calls: Vec::new(),
            held_calls: Vec::new(),
            dev: BTreeMap::new(),
            asked: false,
            bye: None,
            starting_for_room: false,
        },
        written,
        frames,
    )
}

/// Reads one frame the session wrote, which must be there.
pub(super) fn next_frame(written: &std::sync::mpsc::Receiver<Frame>) -> Frame {
    loop {
        let frame = written
            .recv_timeout(Duration::from_secs(2))
            .expect("the session should have written a frame");
        // A plugin's settings and storage, handed over before its module: a
        // test about something else reads past them (`kept_frame` reads them).
        if matches!(
            serde_json::from_slice::<ToHelper>(&frame.payload),
            Ok(ToHelper::Kept { .. })
        ) {
            continue;
        }
        return frame;
    }
}

/// The next frame, `Kept` ones included.
pub(super) fn kept_frame(written: &std::sync::mpsc::Receiver<Frame>) -> Frame {
    written
        .recv_timeout(Duration::from_secs(2))
        .expect("the session should have written a frame")
}

/// The message inside a frame the session wrote.
pub(super) fn message(frame: &Frame) -> ToHelper {
    serde_json::from_slice(&frame.payload).expect("the frame carries a message")
}

/// These sessions never execute Script. Use each manifest's bytes as its
/// placeholder module so different plugins get distinct store directories.
pub(super) fn install_all(directory: &Path, manifests: &[&str]) -> Vec<PluginId> {
    let root = directory.join("plugins");
    let mut ids = Vec::new();
    let mut entries = serde_json::Map::new();
    for &manifest in manifests {
        let script = manifest.as_bytes();
        let plugin = PluginManifest::parse(manifest).expect("a manifest").id;
        let sha = crate::store::sha256(script);
        let stored = root.join("store").join(&sha);
        std::fs::create_dir_all(&stored).expect("a store directory");
        std::fs::write(stored.join("manifest.json"), manifest).expect("a manifest");
        std::fs::write(stored.join("plugin.js"), script).expect("a module");
        entries.insert(
            plugin.to_string(),
            serde_json::json!({"script_sha256": sha, "enabled": true}),
        );
        ids.push(plugin);
    }
    let lock = serde_json::json!({"version": 1, "plugins": entries});
    std::fs::write(root.join("lock.json"), lock.to_string()).expect("a lock file");
    ids
}

pub(super) fn installed(directory: &Path, manifest: &str) -> PluginId {
    install_all(directory, &[manifest])
        .pop()
        .expect("one plugin")
}

/// The plugin system's shared half around a data directory, as the bridge
/// builds it, with a world of the test's own to publish into.
pub(super) fn shared_with_world(
    directory: &Path,
    wake: Arc<dyn Fn(Notice) + Send + Sync>,
    world: Arc<StubWorld>,
) -> Arc<Shared> {
    let bridge = Bridge::open(directory, wake, host(), world).expect("a bridge");
    Arc::clone(&bridge.shared)
}

/// The same, with nothing published into it, for the tests that read nothing.
pub(super) fn shared(directory: &Path, wake: Arc<dyn Fn(Notice) + Send + Sync>) -> Arc<Shared> {
    shared_with_world(directory, wake, Arc::new(StubWorld::new()))
}

/// Where the bridge's notices arrive, in place of the application's event.
pub(super) fn notice_channel() -> (
    Arc<dyn Fn(Notice) + Send + Sync>,
    std::sync::mpsc::Receiver<Notice>,
) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let wake = Arc::new(move |notice: Notice| {
        let _ = sender.send(notice);
    });
    (wake, receiver)
}

/// A runtime to drive the sessions' futures on, which is all a test needs of
/// the application's own.
pub(super) fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("a runtime for the test")
}

/// The application's side of the bridge, as a test gives it: a runtime the test
/// drives, and a helper whose own words go nowhere.
pub(super) struct TestTasks(pub(super) tokio::runtime::Runtime);

impl Spawn for TestTasks {
    fn spawn(&self, work: crate::bridge::tasks::Work) -> anyhow::Result<Task> {
        Ok(Task::new(self.0.spawn(work)))
    }

    fn spawn_blocking(&self, work: Box<dyn FnOnce() + Send + 'static>) -> anyhow::Result<Task> {
        Ok(Task::new(self.0.spawn_blocking(work)))
    }

    fn wait(&self, task: &mut Task, limit: std::time::Duration) -> bool {
        self.0
            .block_on(async { tokio::time::timeout(limit, task).await.is_ok() })
    }
}

/// The host a bridge opened by a test is given.
pub(super) fn host() -> Host {
    Host {
        tasks: Arc::new(TestTasks(runtime())),
        stderr: || spawn::Stderr::Null,
    }
}

/// A bridge over a data directory, with a world nothing published into.
pub(super) fn bridge(directory: &Path, wake: Arc<dyn Fn(Notice) + Send + Sync>) -> Bridge {
    Bridge::open(directory, wake, host(), Arc::new(StubWorld::new())).expect("a bridge")
}

/// One host call, as the helper hands it over, answered the way a guest is.
pub(super) fn ask(
    session: &mut Session,
    written: &std::sync::mpsc::Receiver<Frame>,
    shared: &Arc<Shared>,
    plugin: &PluginId,
    call: HostCall,
) -> HostReturn {
    let frame = Frame::new(
        FrameKind::Request,
        0,
        serde_json::to_vec(&FromHelper::Call {
            plugin: plugin.clone(),
            call: 3,
            request: call,
        })
        .expect("it serializes"),
    );
    assert!(session.on_frame(shared, frame).is_none());
    let reply = next_frame(written);
    let ToHelper::Return { answer, .. } = message(&reply) else {
        panic!("a host call is answered with a return");
    };
    answer
}

impl Shared {
    pub(super) fn grant(
        &self,
        plugin: &PluginId,
        capability: Capability,
        folder: Option<PathBuf>,
    ) -> anyhow::Result<()> {
        let registry = self.registry();
        let permissions = &registry.entry(plugin).unwrap().manifest.permissions;
        self.powerful.allow(plugin, capability, folder, permissions)
    }
}

/// The answer a frame carries back to the guest.
pub(super) fn returned(frame: &Frame) -> (u64, HostReturn) {
    let ToHelper::Return { call, answer, .. } = message(frame) else {
        panic!("a host call is answered with a return");
    };
    (call, answer)
}

/// Run a call that replies inline or hands control to the application.
/// Tests for deferred replies check the corresponding notice or held request.
pub(super) fn call_host(
    shared: &Arc<Shared>,
    plugin: &PluginId,
    method: &str,
    payload: serde_json::Value,
) -> HostReturn {
    let (mut session, written, _inbound) = session_stub();
    let call = HostCall {
        method: method.to_owned(),
        payload,
    };
    runtime().block_on(async { session.on_call(shared, 9, plugin.clone(), call) });
    match written.try_recv() {
        Ok(frame) => {
            let (id, answer) = returned(&frame);
            assert_eq!(id, 9);
            answer
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => HostReturn::Pending {
            tag: "deferred".into(),
        },
        Err(err) => panic!("session disconnected: {err}"),
    }
}

/// Keep the data directory alive while the session uses the installed plugin.
pub(super) fn setup(
    manifest: &str,
) -> (
    tempfile::TempDir,
    PluginId,
    Arc<Shared>,
    std::sync::mpsc::Receiver<Notice>,
) {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), manifest);
    let (wake, notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    (directory, plugin, shared, notices)
}
