use super::*;

/// The Advanced limits: applied at once, shown on the page, and still there
/// when the bridge is opened again.
#[test]
fn changing_the_limits_writes_them_down_and_shows_them_again() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let (wake, _notices) = notice_channel();
    let mut opened = bridge(directory.path(), wake);
    assert_eq!(opened.limits(), limits::Limits::default());
    let grants = Grants::load(directory.path().join("grants.json")).expect("a grants file");
    let view = opened.page(&grants, &|at| at.to_string());
    assert_eq!(
        view.advanced.memory_budget, 2048,
        "the page shows the pair the helper runs with by default"
    );
    assert_eq!(view.advanced.idle_minutes, 5);

    opened
        .set_limits(limits::Limits {
            memory_mib: 512,
            idle_minutes: 15,
        })
        .expect("the choice is written down");
    let stored: serde_json::Value = serde_json::from_slice(
        &std::fs::read(directory.path().join("plugins").join("budget.json"))
            .expect("the choice is in budget.json"),
    )
    .expect("budget.json is JSON");
    assert_eq!(stored["memory_mib"], 512);
    assert_eq!(stored["idle_minutes"], 15);
    let view = opened.page(&grants, &|at| at.to_string());
    assert_eq!(view.advanced.memory_budget, 512, "the page projects it");
    assert_eq!(view.advanced.idle_minutes, 15);
    drop(opened);

    // What was written down is what the next bridge starts with.
    let (wake, _notices) = notice_channel();
    let reopened = bridge(directory.path(), wake);
    assert_eq!(
        reopened.limits(),
        limits::Limits {
            memory_mib: 512,
            idle_minutes: 15
        }
    );
    let view = reopened.page(&grants, &|at| at.to_string());
    assert_eq!(view.advanced.memory_budget, 512);
    assert_eq!(view.advanced.idle_minutes, 15);
}

/// A picker moved with plugins enabled but nothing running starts no helper:
/// choosing limits is not work, and a helper that starts later is told the
/// pair after its `Ready`.
#[test]
fn changing_the_limits_starts_no_helper() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let mut bridge = bridge(directory.path(), wake);
    assert!(bridge.enabled(), "the plugin is on");
    bridge
        .set_limits(limits::Limits {
            memory_mib: 128,
            idle_minutes: 1,
        })
        .expect("the choice is written down");
    assert!(
        bridge.shared().helper_pid().is_none(),
        "no helper process was started"
    );
    assert!(bridge.supervisor.is_none(), "and no supervisor either");
    assert_eq!(bridge.helper(), HelperState::Stopped);
    bridge.shutdown();
}

/// A change that was sent while the old helper was still up can become the
/// supervisor's first command after that helper exits. It is not work: the next
/// real helper reads the shared pair after `Ready`, so this starts nothing.
#[test]
fn a_limits_change_waiting_after_an_exit_starts_no_helper() {
    static STARTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    fn stderr() -> spawn::Stderr {
        STARTS.fetch_add(1, Ordering::Relaxed);
        spawn::Stderr::Null
    }

    let directory = tempfile::tempdir().expect("a temporary directory");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
    commands
        .send(Request::Limits {
            memory_mib: 128,
            idle_minutes: 1,
        })
        .expect("the late change is queued");
    commands
        .send(Request::Shutdown)
        .expect("the test can finish");

    let finished = runtime().block_on(async {
        tokio::time::timeout(
            Duration::from_secs(2),
            supervise(
                None,
                Arc::clone(&shared),
                receiver,
                directory.path().to_owned(),
                stderr,
            ),
        )
        .await
    });
    assert_eq!(
        STARTS.load(Ordering::Relaxed),
        0,
        "the late change never tried to start a replacement helper"
    );
    finished.expect("dropping the late change does not wait for a helper");
    assert!(shared.helper_pid().is_none());
    assert!(shared.off().is_none(), "no failed start was recorded");
}

/// A helper is given the person's limits right after its `Ready` and before
/// any work reaches it, and a change later is one frame with no answer.
#[test]
fn a_helper_gets_the_limits_after_its_hello_and_before_any_work() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let plugin = installed(directory.path(), HOOK_MANIFEST, b"not a real module");
    let (wake, _notices) = notice_channel();
    let shared = shared(directory.path(), wake);
    shared.set_limits(limits::Limits {
        memory_mib: 512,
        idle_minutes: 15,
    });
    let (_session_directory, mut session, written, inbound) = session_stub();
    let (commands, mut receiver) = tokio::sync::mpsc::unbounded_channel::<Request>();
    let run_shared = Arc::clone(&shared);
    let runtime = runtime();
    let running = runtime.spawn(async move { session.run(&run_shared, &mut receiver).await });

    let hello = next_frame(&written);
    assert_eq!(message(&hello), ToHelper::Hello { api: API_VERSION });
    inbound
        .send(Inbound::Frame(Frame::new(
            FrameKind::Hello,
            0,
            serde_json::to_vec(&FromHelper::Ready {
                api: API_VERSION,
                version: "test".to_owned(),
                sandbox: Default::default(),
            })
            .expect("it serializes"),
        )))
        .expect("the session is listening");
    let limits = next_frame(&written);
    assert_eq!(
        message(&limits),
        ToHelper::Limits {
            memory_mib: 512,
            idle_minutes: 15
        },
        "the pair the person chose goes first"
    );
    assert_eq!(limits.id, 0, "no answer is expected for it");

    // Work reaches the helper after it.
    commands
        .send(Request::Activate {
            plugins: vec![plugin],
        })
        .expect("the session is listening");
    let work = next_frame(&written);
    assert!(
        matches!(message(&work), ToHelper::Activate { .. }),
        "the first work frame comes after the limits: {:?}",
        message(&work)
    );

    // A change reaches a running helper as the same frame again.
    commands
        .send(Request::Limits {
            memory_mib: 128,
            idle_minutes: 1,
        })
        .expect("the session is listening");
    let changed = next_frame(&written);
    assert_eq!(changed.id, 0, "no answer is expected for it");
    assert_eq!(
        message(&changed),
        ToHelper::Limits {
            memory_mib: 128,
            idle_minutes: 1
        }
    );

    drop(commands);
    let ending = runtime.block_on(running).expect("the run ends");
    assert!(matches!(ending, Ending::Asked));
}

/// A change to the limits waits for a swap, as an eviction does: lowering the
/// budget evicts, and one that raced a swap would be undoing it.
#[test]
fn a_limits_change_waits_for_a_swap() {
    let (_directory, session, _written, _inbound) = session_stub();
    let change = Request::Limits {
        memory_mib: 128,
        idle_minutes: 1,
    };
    assert!(
        session.holds_for_swap(&change),
        "like an eviction, it goes after the swap"
    );
}
