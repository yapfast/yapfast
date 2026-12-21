//! What the scheduler guarantees, driven by a fake backend.
//!
//! The real backend runs JavaScript; this one records what it was asked to do
//! and can block, sleep or trap on cue, which is what makes ordering and
//! deadlines observable without a guest. Everything here goes through the same
//! public surface the helper uses: [`Message`] in, [`FromHelper`] frames out.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use yapfast_plugin_api::PluginId;
use yapfast_plugin_api::call::{CommandInvocation, CommandOutcome, HostReturn};
use yapfast_plugin_api::event::{EventEnvelope, EventKind, Network};
use yapfast_plugin_api::frame::{Frame, FrameKind, read_frame};
use yapfast_plugin_api::guest::CallResult;
use yapfast_plugin_api::hook::{Draft, HookKind, HookOutcome, HookRequest, HookSubject};
use yapfast_plugin_api::message::{Fault, FaultKind, FromHelper, PluginStatus, ToHelper};

use yapfast_plugin_host::backend::{Backend, CancelToken, Events, LoadSpec, Wait, Waits};
use yapfast_plugin_host::host::apply_limits;
use yapfast_plugin_host::pipe::{Pipe, Signal};
use yapfast_plugin_host::scheduler::{BACKGROUND_CAP, Config, Message, Scheduler};

/// How long a test waits for the scheduler before calling it stuck.
const PATIENCE: Duration = Duration::from_secs(5);

/// The budget these tests count against: 256 MiB, four instances at the
/// largest cap, whatever the helper's default is.
const BUDGET: u64 = 256 << 20;

#[test]
fn interactive_work_goes_before_background_work() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    let b = plugin("b");
    harness.load(&a, 256);
    harness.load(&b, 256);
    harness.live(&a, 101);
    harness.live(&b, 102);

    // Hold the only worker inside a call, so what is queued next is decided
    // with a full mailbox in front of it.
    harness.hold(true);
    harness.send(Message::Command {
        id: 1,
        plugin: a.clone(),
        command: command("blocker"),
    });
    harness.wait_log("command:com.example.a:blocker");

    harness.send(Message::Event {
        id: 2,
        plugin: b.clone(),
        events: Events::new(&[event("e1")], &[]),
    });
    harness.send(Message::Event {
        id: 3,
        plugin: b,
        events: Events::new(&[event("e2")], &[]),
    });
    harness.send(Message::Command {
        id: 4,
        plugin: a,
        command: command("cmd"),
    });
    harness.hold(false);

    harness.wait_replies(6);
    let order = harness.log();
    let command = order.iter().position(|call| call.ends_with(":cmd"));
    let event = order.iter().position(|call| call.ends_with(":e1"));
    assert!(
        command < event,
        "the command should run before the queued events: {order:?}"
    );
    harness.finish();
}

#[test]
fn one_plugins_work_keeps_its_order() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 101);

    harness.hold(true);
    harness.send(Message::Command {
        id: 1,
        plugin: a.clone(),
        command: command("blocker"),
    });
    harness.wait_log("command:com.example.a:blocker");
    for (id, label) in [(2, "e1"), (3, "e2"), (4, "e3")] {
        harness.send(Message::Event {
            id,
            plugin: a.clone(),
            events: Events::new(&[event(label)], &[]),
        });
    }
    harness.hold(false);

    harness.wait_replies(5);
    let order = harness.log();
    let first = order.iter().position(|call| call.ends_with(":e1"));
    let second = order.iter().position(|call| call.ends_with(":e2"));
    let third = order.iter().position(|call| call.ends_with(":e3"));
    assert!(first < second && second < third, "{order:?}");
    harness.finish();
}

#[test]
fn two_plugins_interleave_on_both_workers() {
    let harness = Harness::new(config(2));
    let a = plugin("a");
    let b = plugin("b");
    harness.load(&a, 256);
    harness.load(&b, 256);
    harness.live(&a, 101);
    harness.live(&b, 102);

    // One blocker per plugin first, so each queue is already held by a worker
    // before the commands arrive. Without them the first worker can drain both
    // queues before the second one wakes, and whether it does is the machine's
    // load rather than the scheduler's behaviour.
    harness.hold(true);
    for (id, plugin) in [(9, &a), (19, &b)] {
        harness.send(Message::Command {
            id,
            plugin: plugin.clone(),
            command: command("blocker"),
        });
    }
    harness.wait_log("command:com.example.a:blocker");
    harness.wait_log("command:com.example.b:blocker");

    for round in 0..5 {
        harness.send(Message::Command {
            id: 10 + round,
            plugin: a.clone(),
            command: command(&format!("a{round}")),
        });
        harness.send(Message::Command {
            id: 20 + round,
            plugin: b.clone(),
            command: command(&format!("b{round}")),
        });
    }
    harness.hold(false);
    harness.wait_replies(14);

    let log = harness.log();
    let calls: Vec<&String> = log
        .iter()
        .filter(|call| call.starts_with("command:") && !call.ends_with(":blocker"))
        .collect();
    assert_eq!(calls.len(), 10, "every command should run: {calls:?}");

    // Each plugin's own calls keep their order.
    let for_a: Vec<&str> = calls
        .iter()
        .filter(|call| call.starts_with("command:com.example.a"))
        .map(|call| call.rsplit(':').next().unwrap_or_default())
        .collect();
    assert_eq!(for_a, ["a0", "a1", "a2", "a3", "a4"]);

    // Two queues were in flight at once, which is what the second worker is
    // for: both blockers had entered and were still held when the commands
    // arrived, and they ran on different workers. Their commands need not
    // interleave on a busy machine, since one worker can drain a queue of
    // calls that each take microseconds before the other picks its queue up.
    let blocker_of_a = harness.threads_for("command:com.example.a:blocker");
    let blocker_of_b = harness.threads_for("command:com.example.b:blocker");
    assert_eq!(blocker_of_a.len(), 1, "one worker ran a's blocker");
    assert_eq!(blocker_of_b.len(), 1, "one worker ran b's blocker");
    assert_ne!(
        blocker_of_a[0], blocker_of_b[0],
        "both blockers were in flight at once: {blocker_of_a:?}"
    );
    let threads = harness.threads_for("command:");
    assert_eq!(
        threads.len(),
        2,
        "both workers should have run: {threads:?}"
    );
    harness.finish();
}

#[test]
fn a_call_that_runs_late_is_cancelled_and_faulted() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    // A typing hook has 25 ms for its chain; this call takes three times that.
    harness.sleep(Duration::from_millis(80));

    harness.send(Message::Hook {
        blockers: vec![],
        id: 7,
        chain: vec![a],
        request: HookRequest {
            hook: HookKind::TypingPreSend,
            subject: HookSubject::Draft(Draft {
                room: "room-1".into(),
                body: "hi".into(),
                reply_to: None,
                attachments: Vec::new(),
                reply_ping: None,
                ..Default::default()
            }),
        },
    });

    let reports = harness.wait_until(|reports| {
        reports
            .iter()
            .any(|report| matches!(report, FromHelper::HookDone { .. }))
    });
    assert!(
        reports.iter().any(|report| matches!(
            report,
            FromHelper::Fault {
                fault: Fault {
                    kind: FaultKind::Deadline,
                    ..
                },
                ..
            }
        )),
        "the deadline should be reported as a fault: {reports:?}"
    );
    harness.wait_log("cancel:com.example.a");
    assert!(
        reports.iter().any(|report| matches!(
            report,
            FromHelper::Status {
                status: PluginStatus::Faulted { .. },
                ..
            }
        )),
        "a late call discards the instance: {reports:?}"
    );
    harness.finish();
}

/// Limitless Screenshare on test12, Windows: Go live faulted it with
/// "yf_input: timeout". Its input waited on `voice.go_live`, Yapfast answered
/// late, and the wait woke on Windows' timer tick after the input's 250 ms
/// deadline; the watchdog cancelled a guest that had only waited.
///
/// Here the host call holds the input for 300 ms, past its deadline, as that
/// late wake did. The time is Yapfast's, so nothing is cancelled or faulted,
/// and the next event reaches the same instance.
#[test]
fn a_guest_held_past_its_deadline_by_a_host_call_is_not_faulted() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 101);
    harness.held_by_host(Duration::from_millis(300));

    harness.send(Message::Input {
        id: 0,
        plugin: a.clone(),
        input: yapfast_plugin_api::message::InputEvent::Widget {
            slot: "dialog".to_owned(),
            id: "golive".to_owned(),
            value: String::new(),
            subject: String::new(),
        },
    });
    harness.wait_log("invoke:com.example.a:yf_input");
    harness.held_by_host(Duration::ZERO);
    // Queued behind the input in the plugin's own mailbox, so its answer
    // comes once the input is done.
    harness.send(Message::Event {
        id: 2,
        plugin: a,
        events: Events::new(&[event("after")], &[]),
    });
    harness.wait_for_reply(2);
    let reports = harness.reports();
    assert!(
        !reports
            .iter()
            .any(|report| matches!(report, FromHelper::Fault { .. })),
        "a guest held by Yapfast is not faulted for it: {reports:?}"
    );
    assert!(
        !harness.saw_log("cancel:com.example.a"),
        "nor cancelled: {:?}",
        harness.log()
    );
    assert_eq!(
        harness
            .log()
            .iter()
            .filter(|call| call.starts_with("activate:"))
            .count(),
        1,
        "the event ran on the same instance: {:?}",
        harness.log()
    );
    harness.finish();
}

/// What a guest does after a host call answered is its own time again: one
/// held for a moment and then running three times its hook's 25 ms is still
/// cancelled and faulted.
#[test]
fn a_guest_late_after_a_host_call_answered_is_still_faulted() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.held_by_host(Duration::from_millis(10));
    harness.sleep(Duration::from_millis(80));

    harness.send(Message::Hook {
        blockers: vec![],
        id: 7,
        chain: vec![a],
        request: HookRequest {
            hook: HookKind::TypingPreSend,
            subject: HookSubject::Draft(Draft {
                room: "room-1".into(),
                body: "hi".into(),
                reply_to: None,
                attachments: Vec::new(),
                reply_ping: None,
                ..Default::default()
            }),
        },
    });
    let reports = harness.wait_until(|reports| {
        reports
            .iter()
            .any(|report| matches!(report, FromHelper::HookDone { .. }))
    });
    assert!(
        reports.iter().any(|report| matches!(
            report,
            FromHelper::Fault {
                fault: Fault {
                    kind: FaultKind::Deadline,
                    ..
                },
                ..
            }
        )),
        "the guest's own lateness is a fault: {reports:?}"
    );
    harness.wait_log("cancel:com.example.a");
    harness.finish();
}

/// One fire isn't enough to stop a guest.
///
/// The deadline is stamped before the worker has the backend, and the runtime
/// drops a cancel aimed at a call it isn't holding — one that arrives while the
/// guest is still being set up never reaches it. So the watchdog comes back for a
/// deadline that has passed until the call returns, which is what keeps a
/// spinning guest from holding its worker and its whole hook chain for the 30 s
/// backstop.
#[test]
fn a_deadline_is_fired_again_while_the_call_is_still_out() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 1);
    // Four times the 25 ms a typing hook has.
    harness.sleep(Duration::from_millis(100));

    harness.send(Message::Hook {
        blockers: vec![],
        id: 2,
        chain: vec![a],
        request: HookRequest {
            hook: HookKind::TypingPreSend,
            subject: HookSubject::Draft(Draft {
                room: "room-1".into(),
                body: "hi".into(),
                reply_to: None,
                attachments: Vec::new(),
                reply_ping: None,
                ..Default::default()
            }),
        },
    });
    harness.wait_until(|reports| {
        reports
            .iter()
            .any(|report| matches!(report, FromHelper::HookDone { .. }))
    });

    let cancels = harness
        .log()
        .iter()
        .filter(|call| call.as_str() == "cancel:com.example.a")
        .count();
    assert!(
        cancels > 1,
        "the deadline is fired until the call is over, not once: {cancels}"
    );
    harness.finish();
}

#[test]
fn a_plugin_is_asked_how_a_person_looks_through_its_own_export() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 101);

    harness.send(Message::Identity {
        id: 3,
        plugin: a,
        request: yapfast_plugin_api::identity::IdentityRequest {
            person: "person-1".into(),
            server: Some("server-1".into()),
            name: "Ada".into(),
            username: None,
            own: false,
        },
    });

    // The question reaches the plugin's own export, not a host call: only the
    // helper holds the instance, so `yf_identity` is the answer.
    harness.wait_log("invoke:com.example.a:yf_identity");
    let reports = harness.wait_until(|reports| {
        reports
            .iter()
            .any(|report| matches!(report, FromHelper::Identity { .. }))
    });
    assert!(
        reports.iter().any(|report| matches!(
            report,
            FromHelper::Identity { person, server, .. }
                if person == "person-1" && server.as_deref() == Some("server-1")
        )),
        "the pair the parent asked about comes back with the answer: {reports:?}"
    );
    harness.finish();
}

#[test]
fn three_traps_in_a_window_suspend_a_plugin() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.trap("command:");

    for id in 1..=3 {
        harness.send(Message::Command {
            id,
            plugin: a.clone(),
            command: command("boom"),
        });
    }

    let reports = harness.wait_until(|reports| {
        reports.iter().any(|report| {
            matches!(
                report,
                FromHelper::Status {
                    status: PluginStatus::Suspended { .. },
                    ..
                }
            )
        })
    });
    let faults = reports
        .iter()
        .filter(|report| matches!(report, FromHelper::Fault { .. }))
        .count();
    assert_eq!(faults, 3, "each trap is a fault: {reports:?}");

    // Suspended for the session: a fourth command is answered, not run.
    harness.send(Message::Command {
        id: 4,
        plugin: a,
        command: command("again"),
    });
    let reports = harness.wait_until(|reports| {
        reports.iter().any(|report| {
            matches!(
                report,
                FromHelper::CommandDone {
                    outcome: CommandOutcome::Failed { .. },
                    ..
                }
            )
        })
    });
    assert!(reports.iter().any(|report| matches!(
        report,
        FromHelper::CommandDone {
            outcome: CommandOutcome::Failed { .. },
            ..
        }
    )));
    harness.finish();
}

/// A suspension lasts the session, and a person turning the plugin back on is
/// the one thing that ends it: an activation after a disable starts with a
/// clean account rather than with the strikes that stopped the plugin.
#[test]
fn activating_a_suspended_plugin_lifts_the_suspension() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    let b = plugin("b");
    harness.load(&a, 256);
    harness.load(&b, 256);
    harness.live(&a, 1);
    // b is what keeps the helper alive across the disable, so the activation
    // reaches a helper that still has the suspended plugin in its slots.
    harness.live(&b, 2);
    harness.trap("command:com.example.a");

    for id in 1..=3 {
        harness.send(Message::Command {
            id,
            plugin: a.clone(),
            command: command("boom"),
        });
    }
    harness.wait_until(|reports| {
        reports.iter().any(|report| {
            matches!(
                report,
                FromHelper::Status {
                    plugin,
                    status: PluginStatus::Suspended { .. },
                } if *plugin == a
            )
        })
    });

    // Off and on again, as the page does it.
    harness.send(Message::Deactivate {
        id: 10,
        plugin: a.clone(),
    });
    harness.wait_for_reply(10);
    harness.trap("nothing:");
    harness.activate(&a, 11);
    harness.wait_until(|reports| {
        reports.iter().any(|report| {
            matches!(
                report,
                FromHelper::Activated { plugin, .. } if *plugin == a
            )
        })
    });

    // The strikes went with the suspension: one more fault faults the plugin
    // rather than suspending it again after a single failure.
    harness.trap("command:com.example.a");
    harness.send(Message::Command {
        id: 12,
        plugin: a.clone(),
        command: command("boom again"),
    });
    let reports = harness.wait_until(|reports| {
        let Some(resumed) = resumed_at(reports, &a) else {
            return false;
        };
        reports[resumed..]
            .iter()
            .any(|report| matches!(report, FromHelper::Fault { plugin, .. } if *plugin == a))
    });
    let resumed = resumed_at(&reports, &a).expect("the suspension was lifted");
    assert!(
        !reports[resumed..].iter().any(|report| matches!(
            report,
            FromHelper::Status {
                status: PluginStatus::Suspended { .. },
                ..
            }
        )),
        "one fault after the person turned it on is a fault, not a suspension: {reports:?}"
    );
    harness.finish();
}

/// Where a plugin's `enabled` status was last reported, which is the one that
/// says a suspension was lifted: eviction reports the same status, and every one
/// of those comes before it.
fn resumed_at(reports: &[FromHelper], plugin: &PluginId) -> Option<usize> {
    reports.iter().rposition(|report| {
        matches!(
            report,
            FromHelper::Status {
                plugin: reported,
                status: PluginStatus::Enabled,
            } if reported == plugin
        )
    })
}

/// Usage is told at most once a second, and the calls inside that second are
/// told when it is up, rather than waiting for a call that may never come.
#[test]
fn the_calls_after_the_last_report_are_told_within_a_second() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 101);
    for id in 2..5 {
        harness.send(Message::Event {
            id,
            plugin: a.clone(),
            events: Events::new(&[event("e")], &[]),
        });
    }
    harness.wait_replies(4);
    let reports = harness.wait_until(|reports| {
        reports
            .iter()
            .any(|report| matches!(report, FromHelper::Usage { calls, .. } if *calls >= 3))
    });
    let told = reports
        .iter()
        .filter(|report| matches!(report, FromHelper::Usage { .. }))
        .count();
    assert!(told <= 3, "told at most once a second, not {told} times");
    harness.finish();
}

#[test]
fn idle_eviction_leaves_an_instance_holding_a_timer() {
    let harness = Harness::new(Config {
        workers: 1,
        idle_after: Duration::from_millis(40),
        budget_bytes: BUDGET,
    });
    let a = plugin("a");
    let b = plugin("b");
    harness.load(&a, 256);
    harness.load(&b, 256);
    harness.live(&a, 1);
    harness.live(&b, 2);
    harness.report(&b, Wait::Timer(true));

    let reports = harness.wait_until(|reports| {
        reports.iter().any(|report| {
            matches!(
                report,
                FromHelper::Status {
                    plugin,
                    status: PluginStatus::Enabled,
                } if *plugin == a
            )
        })
    });
    assert!(
        !reports.iter().any(|report| matches!(
            report,
            FromHelper::Status {
                plugin,
                status: PluginStatus::Enabled,
            } if *plugin == b
        )),
        "a plugin holding a timer is not idle: {reports:?}"
    );
    let log = harness.log();
    assert!(log.contains(&"evict:com.example.a".to_string()), "{log:?}");
    assert!(!log.contains(&"evict:com.example.b".to_string()), "{log:?}");
    harness.finish();
}

/// A plugin in a hook chain keeps its instance however long it sits: the next
/// hook has tens of milliseconds, which a fresh instance would spend before
/// the guest ran. The plugin beside it, in no chain, goes as idle ones do.
#[test]
fn idle_eviction_leaves_a_plugin_in_a_hook_chain() {
    let harness = Harness::new(Config {
        workers: 1,
        idle_after: Duration::from_millis(40),
        budget_bytes: BUDGET,
    });
    let a = plugin("a");
    let b = plugin("b");
    harness.load(&a, 256);
    harness.load_with(&b, 256, true);
    harness.live(&a, 1);
    harness.live(&b, 2);
    harness.wait_log("evict:com.example.a");
    std::thread::sleep(Duration::from_millis(200));
    let log = harness.log();
    assert!(!log.contains(&"evict:com.example.b".to_string()), "{log:?}");
    harness.finish();
}

/// A guest that made a host call and returned is not idle: the answer is the
/// only thing that resumes it, and evicting the instance would leave the answer
/// arriving for a call nobody has.
#[test]
fn a_plugin_waiting_for_an_answer_is_not_idle() {
    let harness = Harness::new(Config {
        workers: 1,
        idle_after: Duration::from_millis(40),
        budget_bytes: BUDGET,
    });
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 1);

    // The guest asked the parent something — an HTTP fetch, a storage write —
    // and returned pending. The runtime reports the wait, and this is the
    // account that keeps the instance off the eviction list.
    harness.report(&a, Wait::Call(7));
    assert_eq!(
        harness.scheduler.waiting(&a),
        1,
        "a pending call is a hold, and it is the only record of it"
    );

    // Well past the idle timeout with nothing else to do: the instance stays,
    // because it has work in the world rather than work in its mailbox.
    thread::sleep(Duration::from_millis(150));
    let log = harness.log();
    assert!(!log.contains(&"evict:com.example.a".to_string()), "{log:?}");

    // The answer settles the call, and the instance is idle again from there.
    harness.send(Message::Return {
        plugin: a.clone(),
        call: 7,
        answer: HostReturn::Unsupported,
    });
    harness.wait_log("answer:com.example.a:7");
    assert_eq!(harness.scheduler.waiting(&a), 0, "the answer ends the wait");
    harness.wait_until(|reports| {
        reports.iter().any(|report| {
            matches!(
                report,
                FromHelper::Status {
                    plugin,
                    status: PluginStatus::Enabled,
                } if *plugin == a
            )
        })
    });
    harness.finish();
}

/// The parent answers every request, including the posts nothing waits on. An
/// answer to one of those must not take the hold off a call still in flight, so
/// the account keeps ids rather than a count.
#[test]
fn an_answer_nothing_was_held_for_does_not_settle_a_pending_call() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 1);
    harness.report(&a, Wait::Call(7));

    harness.send(Message::Return {
        plugin: a.clone(),
        call: 99,
        answer: HostReturn::Unsupported,
    });
    harness.wait_log("answer:com.example.a:99");
    assert_eq!(
        harness.scheduler.waiting(&a),
        1,
        "a post's answer is not the answer a fetch is waiting for"
    );
    harness.finish();
}

#[test]
fn deactivation_releases_the_old_instances_waits() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 1);
    harness.report(&a, Wait::Call(7));
    harness.send(Message::Deactivate {
        id: 2,
        plugin: a.clone(),
    });
    harness.wait_for_reply(2);
    assert_eq!(harness.scheduler.waiting(&a), 0);
    harness.live(&a, 3);
    harness.report(&a, Wait::Call(8));
    harness.send(Message::Return {
        plugin: a.clone(),
        call: 7,
        answer: HostReturn::Unsupported,
    });
    harness.wait_log("answer:com.example.a:7");
    assert_eq!(harness.scheduler.waiting(&a), 1);
    harness.finish();
}

/// Answers that arrive while the plugin is busy go to the guest together, in
/// one `yf_event`, rather than one guest call each.
#[test]
fn answers_queued_while_the_plugin_is_busy_arrive_in_one_call() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 1);
    for call in [7, 8, 9] {
        harness.report(&a, Wait::Call(call));
    }

    harness.hold(true);
    harness.send(Message::Command {
        id: 2,
        plugin: a.clone(),
        command: command("blocker"),
    });
    harness.wait_log("command:com.example.a:blocker");
    for call in [7, 8, 9] {
        harness.send(Message::Return {
            plugin: a.clone(),
            call,
            answer: HostReturn::Unsupported,
        });
    }
    harness.hold(false);

    harness.wait_log("answer:com.example.a:7,8,9");
    let answers = harness
        .log()
        .iter()
        .filter(|call| call.starts_with("answer:"))
        .count();
    assert_eq!(
        answers,
        1,
        "three answers, one guest call: {:?}",
        harness.log()
    );
    assert_eq!(
        harness.scheduler.waiting(&a),
        0,
        "every answer settles its call"
    );
    harness.finish();
}

/// A plugin that can't keep up doesn't grow its lane without end: past the cap
/// the oldest background job is answered as if the plugin said nothing.
#[test]
fn a_full_background_lane_answers_its_oldest_job_as_nothing() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 1);

    harness.hold(true);
    harness.send(Message::Command {
        id: 1,
        plugin: a.clone(),
        command: command("blocker"),
    });
    harness.wait_log("command:com.example.a:blocker");
    let events = BACKGROUND_CAP as u64 + 1;
    for index in 0..events {
        harness.send(Message::Event {
            id: 10 + index,
            plugin: a.clone(),
            events: Events::new(&[event(&format!("e{index}"))], &[]),
        });
    }
    // The first event was pushed out, and answered, while the worker was held.
    harness.wait_for_reply(10);
    harness.hold(false);

    harness.wait_log(&format!("event:com.example.a:e{}", events - 1));
    let log = harness.log();
    assert!(
        !log.contains(&"event:com.example.a:e0".to_string()),
        "the oldest event was dropped, not run"
    );
    assert!(log.contains(&"event:com.example.a:e1".to_string()));
    harness.finish();
}

#[test]
fn going_over_the_memory_budget_evicts_the_least_recently_used() {
    let harness = Harness::new(config(1));
    let plugins: Vec<PluginId> = ["a", "b", "c", "d"]
        .iter()
        .map(|name| plugin(name))
        .collect();
    // Four instances of 1024 pages are 256 MiB, which is the helper's whole
    // budget: the fifth has to displace one of them.
    for (index, plugin) in plugins.iter().enumerate() {
        harness.load(plugin, 1024);
        harness.live(plugin, index as u64 + 1);
    }
    let e = plugin("e");
    harness.load(&e, 1024);
    harness.activate(&e, 5);

    harness.wait_until(|reports| {
        reports.iter().any(|report| {
            matches!(
                report,
                FromHelper::Activated { plugin, .. } if *plugin == e
            )
        })
    });
    let log = harness.log();
    assert!(
        log.contains(&"evict:com.example.a".to_string()),
        "the least recently used instance should go first: {log:?}"
    );
    assert!(
        !log.contains(&"evict:com.example.b".to_string()),
        "only the one instance was needed: {log:?}"
    );
    harness.finish();
}

/// A lower budget makes room by evicting the least recently used instances,
/// and exactly as many as the budget needs.
#[test]
fn lowering_the_budget_evicts_the_least_recently_used_and_only_those() {
    let harness = Harness::new(config(1));
    let plugins: Vec<PluginId> = ["a", "b", "c", "d"]
        .iter()
        .map(|name| plugin(name))
        .collect();
    // Four maximum-cap instances are 256 MiB, the whole starting budget; the
    // 128 MiB this is lowered to leaves room for two of them.
    for (index, name) in plugins.iter().enumerate() {
        harness.load(name, 1024);
        harness.live(name, index as u64 + 1);
    }

    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        128 << 20,
    );

    harness.wait_log("evict:com.example.a");
    harness.wait_log("evict:com.example.b");
    // c answers a command, which both settles the evictions and says the
    // newest two instances were left alone.
    harness.send(Message::Command {
        id: 5,
        plugin: plugins[2].clone(),
        command: command("still-here"),
    });
    harness.wait_log("command:com.example.c:still-here");
    let log = harness.log();
    assert!(!log.contains(&"evict:com.example.c".to_string()), "{log:?}");
    assert!(!log.contains(&"evict:com.example.d".to_string()), "{log:?}");
    harness.finish();
}

/// A budget lowered below what the live caps need evicts only what may go: an
/// instance a guest is waiting on, or one holding a timer, stays even when
/// that leaves the helper over budget.
#[test]
fn a_held_instance_survives_a_lower_budget_and_the_helper_stays_over() {
    let harness = Harness::new(config(1));
    let plugins: Vec<PluginId> = ["a", "b", "c", "d"]
        .iter()
        .map(|name| plugin(name))
        .collect();
    for (index, name) in plugins.iter().enumerate() {
        harness.load(name, 1024);
        harness.live(name, index as u64 + 1);
    }
    // b waits on an answer, c on a timer, d on an answer of its own: only the
    // oldest instance is one the budget may take.
    harness.report(&plugins[1], Wait::Call(7));
    harness.report(&plugins[2], Wait::Timer(true));
    harness.report(&plugins[3], Wait::Call(8));

    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        128 << 20,
    );

    harness.wait_log("evict:com.example.a");
    let log = harness.log();
    for name in ["b", "c", "d"] {
        assert!(
            !log.contains(&format!("evict:com.example.{name}")),
            "an instance that is held is not evicted: {log:?}"
        );
    }
    // 192 MiB of held caps remain against a 128 MiB budget: the helper stays
    // over rather than dropping an instance a guest is waiting on.
    assert_eq!(harness.scheduler.waiting(&plugins[1]), 1, "the hold stands");
    assert_eq!(harness.scheduler.waiting(&plugins[3]), 1, "the hold stands");
    harness.finish();
}

/// A lower budget chooses its victims before any worker can carry the
/// evictions out, and the world moves in between: a guest can leave an
/// instance waiting, the parent can queue it work. The victims are checked
/// again where the drop happens, so what arrived after the choice keeps its
/// instance; the one nothing arrived for is still dropped.
#[test]
fn a_lower_budget_rechecks_its_victims_before_dropping_them() {
    let harness = Harness::new(config(1));
    let plugins: Vec<PluginId> = ["a", "b", "c", "d"]
        .iter()
        .map(|name| plugin(name))
        .collect();
    // Four maximum-cap instances are 256 MiB, the whole starting budget.
    for (index, name) in plugins.iter().enumerate() {
        harness.load(name, 1024);
        harness.live(name, index as u64 + 1);
    }

    // The only worker is held inside d's call, so nothing a lower budget
    // queues can run until the test says so. d is busy, which is also what
    // keeps it off the victims: a, b and c are the least recently used.
    harness.hold(true);
    harness.send(Message::Command {
        id: 5,
        plugin: plugins[3].clone(),
        command: command("blocker"),
    });
    harness.wait_log("command:com.example.d:blocker");

    // 64 MiB against 256 MiB of caps: room for one instance, so the budget
    // takes the three oldest.
    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        64 << 20,
    );

    // The victims are chosen and queued, and now the world moves: a is left
    // waiting by a guest, and b is given work of its own.
    harness.report(&plugins[0], Wait::Call(7));
    harness.send(Message::Command {
        id: 6,
        plugin: plugins[1].clone(),
        command: command("arrived-later"),
    });
    harness.hold(false);

    // b's work runs — it was queued behind b's eviction and must outlive it —
    // and only the one victim nothing arrived for is dropped.
    harness.wait_for_reply(6);
    harness.wait_log("evict:com.example.c");
    let log = harness.log();
    let evicted: Vec<&str> = log
        .iter()
        .filter(|call| call.starts_with("evict:"))
        .map(|call| call.as_str())
        .collect();
    assert_eq!(
        evicted,
        ["evict:com.example.c"],
        "a hold or work arriving after the victims were chosen keeps the instance: {log:?}"
    );
    assert_eq!(
        harness.scheduler.waiting(&plugins[0]),
        1,
        "the hold a guest left stands"
    );
    harness.finish();
}

/// A queued victim that another drop has already made unnecessary is not
/// evicted when its turn comes.
///
/// A lowered budget queues its victims as work, and the world moves before a
/// worker reaches them: here the parent's own `Evict` takes one instance away
/// first. At execution the caps are 192 MiB against a 192 MiB budget — not
/// over any more — so the victim that drop made unnecessary keeps its
/// instance.
#[test]
fn a_queued_victim_another_drop_made_unnecessary_is_kept() {
    let harness = Harness::new(config(1));
    let plugins: Vec<PluginId> = ["a", "b", "c", "d"]
        .iter()
        .map(|name| plugin(name))
        .collect();
    // Four maximum-cap instances are 256 MiB, the whole starting budget.
    for (index, name) in plugins.iter().enumerate() {
        harness.load(name, 1024);
        harness.live(name, index as u64 + 1);
    }

    // The only worker is held inside d's call: d is busy, which is what keeps
    // it off the victims, and nothing runs until the test says so.
    harness.hold(true);
    harness.send(Message::Command {
        id: 5,
        plugin: plugins[3].clone(),
        command: command("blocker"),
    });
    harness.wait_log("command:com.example.d:blocker");

    // The parent takes c now, queued ahead of anything the budget queues;
    // c has work of its own, so the budget's only victim is a.
    harness.send(Message::Evict {
        plugin: plugins[2].clone(),
    });
    // 192 MiB against 256 MiB of caps: one instance has to go, the oldest.
    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        192 << 20,
    );
    // Behind the victim in d's own mailbox, so its reply says the victim's
    // job has run and whatever the worker did about a is done.
    harness.send(Message::Command {
        id: 6,
        plugin: plugins[3].clone(),
        command: command("marker"),
    });
    harness.hold(false);
    harness.wait_for_reply(6);

    // The proof that a kept its own instance arrives after its job ran.
    for (id, name) in [(7u64, &plugins[0]), (8, &plugins[1])] {
        harness.send(Message::Command {
            id,
            plugin: name.clone(),
            command: command("still-here"),
        });
    }
    harness.wait_for_reply(8);

    let log = harness.log();
    let evicted: Vec<&str> = log
        .iter()
        .filter(|call| call.starts_with("evict:"))
        .map(|call| call.as_str())
        .collect();
    assert_eq!(
        evicted,
        ["evict:com.example.c"],
        "the drop c's eviction made unnecessary is not carried out: {log:?}"
    );
    for name in ["a", "b", "d"] {
        let activate = format!("activate:com.example.{name}");
        assert_eq!(
            log.iter()
                .filter(|call| call.as_str() == activate.as_str())
                .count(),
            1,
            "{name} answered on its own instance, not a fresh one: {log:?}"
        );
    }
    harness.finish();
}

/// A queued victim a raised budget has made unnecessary is not evicted when
/// its turn comes.
///
/// The victims of a lower budget are queued before a worker can reach them,
/// and the person can raise the budget again in between. The check at
/// execution measures the caps against the budget that is in force then —
/// 256 MiB against 256 MiB, not over — so nothing is dropped at all.
#[test]
fn a_queued_victim_a_raised_budget_made_unnecessary_is_kept() {
    let harness = Harness::new(config(1));
    let plugins: Vec<PluginId> = ["a", "b", "c", "d"]
        .iter()
        .map(|name| plugin(name))
        .collect();
    // Four maximum-cap instances are 256 MiB, the whole starting budget.
    for (index, name) in plugins.iter().enumerate() {
        harness.load(name, 1024);
        harness.live(name, index as u64 + 1);
    }

    // The only worker is held inside d's call, so nothing a lower budget
    // queues can run until the test says so.
    harness.hold(true);
    harness.send(Message::Command {
        id: 5,
        plugin: plugins[3].clone(),
        command: command("blocker"),
    });
    harness.wait_log("command:com.example.d:blocker");

    // 64 MiB against 256 MiB of caps: the three oldest have to go.
    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        64 << 20,
    );
    // The person changes their mind before a worker reaches one of them.
    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        256 << 20,
    );
    // Behind the victims in d's own mailbox, so its reply says their jobs
    // have run and whatever the worker did about them is done.
    harness.send(Message::Command {
        id: 6,
        plugin: plugins[3].clone(),
        command: command("marker"),
    });
    harness.hold(false);
    harness.wait_for_reply(6);

    for (id, name) in [(7u64, &plugins[0]), (8, &plugins[1]), (9, &plugins[2])] {
        harness.send(Message::Command {
            id,
            plugin: name.clone(),
            command: command("still-here"),
        });
    }
    harness.wait_for_reply(9);

    let log = harness.log();
    assert!(
        !log.iter().any(|call| call.starts_with("evict:")),
        "a raised budget leaves the queued victims alone: {log:?}"
    );
    for name in ["a", "b", "c"] {
        let activate = format!("activate:com.example.{name}");
        assert_eq!(
            log.iter()
                .filter(|call| call.as_str() == activate.as_str())
                .count(),
            1,
            "{name} answered on its own instance, not a fresh one: {log:?}"
        );
    }
    harness.finish();
}

/// Work arriving as a lowered budget's victim is dropped takes the ordinary
/// path: a fresh activation of its own, and an activation of another plugin
/// that the dead cap must not refuse.
///
/// The drop is held at the instant the runtime is told, which is where the
/// fix shows. The instance is already logically gone by then, so c's
/// activation sees the 128 MiB of room the budget has and is admitted; a cap
/// counted after it is dead would refuse c and evict b for room that is
/// already there. a's own work, arriving with it, runs against a fresh
/// activation of its own rather than the dropped instance.
#[test]
fn work_arriving_with_a_conditional_drop_takes_the_ordinary_path() {
    let harness = Harness::new(config(2));
    let a = plugin("a");
    let b = plugin("b");
    let c = plugin("c");
    // a's cap is 128 MiB; b's and c's are 64 MiB each.
    harness.load(&a, 2048);
    harness.load(&b, 1024);
    harness.load(&c, 1024);
    harness.live(&a, 1);
    harness.live(&b, 2);

    // Hold the drop of a where it happens: the world moves at the instant the
    // runtime is told to let the instance go.
    harness.hold_drop(&a);
    // 128 MiB against 192 MiB of caps: the one instance the budget may take
    // has to go, and it is a.
    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        128 << 20,
    );
    harness.wait_log("evict:com.example.a");

    // c's activation arrives while a's drop is held. The dead cap must not
    // count against it: b's 64 MiB and c's 64 MiB are the whole budget.
    harness.activate(&c, 10);
    harness.wait_for_reply(10);
    // a's own work arrives after the decision that dropped its instance.
    harness.send(Message::Command {
        id: 11,
        plugin: a.clone(),
        command: command("later"),
    });
    harness.release_drop();
    harness.wait_for_reply(11);

    let reports = harness.reports();
    assert!(
        reports.iter().any(|report| matches!(
            report,
            FromHelper::Activated { plugin, .. } if *plugin == c
        )),
        "c's activation is admitted against the room the drop left: {reports:?}"
    );
    assert!(
        reports.iter().any(|report| matches!(
            report,
            FromHelper::CommandDone {
                plugin,
                outcome: CommandOutcome::None,
            } if *plugin == a
        )),
        "a's work runs to an answer of its own: {reports:?}"
    );
    let log = harness.log();
    assert_eq!(
        log.iter()
            .filter(|call| call.as_str() == "evict:com.example.a")
            .count(),
        1,
        "a's instance is dropped once: {log:?}"
    );
    assert_eq!(
        log.iter()
            .filter(|call| call.as_str() == "activate:com.example.a")
            .count(),
        2,
        "a's work runs against a fresh activation, not the dropped instance: {log:?}"
    );
    let fresh = log
        .iter()
        .rposition(|call| call.as_str() == "activate:com.example.a")
        .expect("a's fresh activation is in the log");
    let ran = log
        .iter()
        .position(|call| call.as_str() == "command:com.example.a:later")
        .expect("a's work ran");
    assert!(
        fresh < ran,
        "the fresh activation comes before its work: {log:?}"
    );
    harness.finish();
}

/// Two workers cannot both spend the same free memory: an admitted activation
/// reserves its cap before entering the backend, so the other activation is
/// refused instead of taking the combined live caps over the budget.
#[test]
fn concurrent_activations_reserve_their_memory_before_entering_the_backend() {
    let harness = Harness::new(config(2));
    let resident = plugin("resident");
    let a = plugin("a");
    let b = plugin("b");
    for plugin in [&resident, &a, &b] {
        harness.load(plugin, 2048);
    }
    // The resident's 128 MiB may not be evicted, leaving room for exactly one
    // of the two 128 MiB activations under the 256 MiB budget these tests use.
    harness.live(&resident, 1);
    harness.report(&resident, Wait::Call(7));
    harness.hold(true);
    harness.activate(&a, 2);
    harness.activate(&b, 3);

    // One activation reaches the fake backend and stays there. The other must
    // answer with its refusal. If both reach the backend, the old unreserved
    // admission bug has just let them spend the same 128 MiB twice.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let log = harness.log();
        let activations = log
            .iter()
            .filter(|call| {
                call.as_str() == "activate:com.example.a"
                    || call.as_str() == "activate:com.example.b"
            })
            .count();
        if activations == 2 {
            harness.hold(false);
            panic!("both activations entered the backend against one slot's room: {log:?}");
        }
        if activations == 1 && harness.reply_count() >= 2 {
            break;
        }
        if Instant::now() >= deadline {
            harness.hold(false);
            panic!(
                "one activation was not held while the other was refused: {:?} {:?}",
                log,
                harness.reports()
            );
        }
        thread::sleep(Duration::from_millis(2));
    }
    harness.hold(false);
    harness.wait_replies(3);

    let log = harness.log();
    assert!(
        !log.contains(&"evict:com.example.resident".to_string()),
        "{log:?}"
    );
    let mut refused: Vec<PluginId> = harness
        .reports()
        .into_iter()
        .filter_map(|report| match report {
            FromHelper::Fault { plugin, fault }
                if (plugin == a || plugin == b) && fault.reason.contains("256 MiB") =>
            {
                Some(plugin)
            }
            _ => None,
        })
        .collect();
    refused.sort();
    refused.dedup();
    assert_eq!(
        refused.len(),
        1,
        "exactly one activation is refused: {log:?}"
    );
    harness.finish();
}

/// Admission evicts a different slot without owning its task. The victim stays
/// busy until that drop finishes, so work queued meanwhile cannot activate a
/// fresh instance that the same in-flight drop could then take away.
#[test]
fn admission_holds_a_victim_until_its_drop_finishes() {
    let harness = Harness::new(config(2));
    let victim = plugin("victim");
    let marker = plugin("marker");
    let incoming = plugin("incoming");
    harness.load(&victim, 1024);
    harness.load(&marker, 1024);
    harness.load(&incoming, 3072);
    harness.live(&victim, 1);
    harness.live(&marker, 2);

    // The incoming 192 MiB needs the LRU victim's 64 MiB. Hold that drop at the
    // backend, after admission has reserved it but before it can return.
    harness.hold_drop(&victim);
    harness.activate(&incoming, 3);
    harness.wait_log("evict:com.example.victim");

    // The other worker takes the marker only after skipping the busy victim.
    // Without that reservation it takes the earlier victim job first and a
    // second activation enters the backend while its first drop is still held.
    harness.send(Message::Command {
        id: 4,
        plugin: victim,
        command: command("after-drop"),
    });
    harness.send(Message::Command {
        id: 5,
        plugin: marker,
        command: command("free-worker"),
    });
    harness.wait_for_reply(5);
    let before_release = harness.log();
    let early_activations = before_release
        .iter()
        .filter(|call| call.as_str() == "activate:com.example.victim")
        .count();
    harness.release_drop();
    assert_eq!(
        early_activations, 1,
        "no fresh activation may enter before the old drop returns: {before_release:?}"
    );

    harness.wait_for_reply(3);
    harness.wait_for_reply(4);
    let log = harness.log();
    let evicted = log
        .iter()
        .position(|call| call == "evict:com.example.victim")
        .expect("the old instance was dropped");
    let activations: Vec<usize> = log
        .iter()
        .enumerate()
        .filter(|(_, call)| call.as_str() == "activate:com.example.victim")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        activations.len(),
        2,
        "the queued work reactivates once: {log:?}"
    );
    assert!(
        evicted < activations[1],
        "the fresh activation follows the completed drop: {log:?}"
    );
    harness.finish();
}

/// The watchdog commits an idle eviction and holds its slot before dropping the
/// backend instance. Work queued during that backend call waits, then activates
/// a fresh instance instead of calling into the one being dropped.
#[test]
fn idle_eviction_holds_its_victim_until_the_drop_finishes() {
    let harness = Harness::new(Config {
        workers: 1,
        idle_after: Duration::from_millis(40),
        budget_bytes: BUDGET,
    });
    let victim = plugin("victim");
    let marker = plugin("marker");
    harness.load(&victim, 256);
    harness.load(&marker, 256);
    harness.hold_drop(&victim);
    harness.live(&victim, 1);
    harness.live(&marker, 2);
    // The timer keeps the marker out of the idle set while leaving its worker
    // free to answer the marker command below.
    harness.report(&marker, Wait::Timer(true));
    harness.wait_log("evict:com.example.victim");

    harness.send(Message::Command {
        id: 3,
        plugin: victim,
        command: command("after-drop"),
    });
    harness.send(Message::Command {
        id: 4,
        plugin: marker,
        command: command("free-worker"),
    });
    // Reaching the later marker proves the worker had the chance to claim the
    // earlier victim job. A correct busy reservation makes it skip that job.
    harness.wait_for_reply(4);
    let before_release = harness.log();
    let early_work = before_release.contains(&"command:com.example.victim:after-drop".to_string());
    harness.release_drop();
    assert!(
        !early_work,
        "work entered the victim while its idle drop was still held: {before_release:?}"
    );

    harness.wait_for_reply(3);
    let log = harness.log();
    let evicted = log
        .iter()
        .position(|call| call == "evict:com.example.victim")
        .expect("the idle instance was dropped");
    let activations: Vec<usize> = log
        .iter()
        .enumerate()
        .filter(|(_, call)| call.as_str() == "activate:com.example.victim")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        activations.len(),
        2,
        "the queued work reactivates once: {log:?}"
    );
    assert!(
        evicted < activations[1],
        "the fresh activation follows the completed idle drop: {log:?}"
    );
    harness.finish();
}

/// The activation after a lower budget is refused with the budget the person
/// set, and such a refusal is the helper's limit rather than the plugin's
/// doing: it costs no strike, or three of them would suspend the plugin.
#[test]
fn an_optional_filter_cannot_skip_a_required_filter() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    let b = plugin("b");
    for id in [&a, &b] {
        harness.load(id, 256);
        harness.hook_answer(
            id,
            HookOutcome::Block {
                reason: id.to_string(),
            },
        );
    }
    harness.send(Message::Hook {
        id: 21,
        chain: vec![a, b.clone()],
        blockers: vec![b.clone()],
        request: HookRequest {
            hook: HookKind::MessagePreSend,
            subject: HookSubject::Draft(Draft {
                room: "room-1".into(),
                body: "held".into(),
                reply_to: None,
                attachments: Vec::new(),
                reply_ping: None,
                ..Default::default()
            }),
        },
    });
    harness.wait_for_reply(21);
    assert!(harness.reports().iter().any(|report| matches!(report,
        FromHelper::HookDone { outcome: HookOutcome::Block { .. }, by: Some(id), .. } if id == &b
    )));
    harness.finish();
}

#[test]
fn an_unavailable_interceptor_is_reported_in_the_hook_result() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    let b = plugin("b");
    let c = plugin("c");
    harness.load(&a, 1024);
    harness.load(&b, 1024);
    harness.live(&a, 1);
    harness.live(&b, 2);
    // Both are held, so a 128 MiB budget takes nothing from them and leaves no
    // room for a third maximum-cap instance.
    harness.report(&a, Wait::Call(7));
    harness.report(&b, Wait::Timer(true));
    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        128 << 20,
    );
    harness.load_with(&c, 1024, true);
    harness.activate(&c, 10);

    harness.send(Message::Hook {
        blockers: vec![],
        id: 11,
        chain: vec![c.clone()],
        request: HookRequest {
            hook: HookKind::MessagePreSend,
            subject: HookSubject::Draft(Draft {
                room: "room-1".into(),
                body: "held".into(),
                reply_to: None,
                attachments: Vec::new(),
                reply_ping: None,
                ..Default::default()
            }),
        },
    });
    harness.wait_for_reply(11);
    let reports = harness.reports();
    assert!(
        reports.iter().any(|report| matches!(report,
            FromHelper::HookDone { failures, .. } if failures.iter().any(|(id, _)| id == &c)
        )),
        "{reports:?}"
    );
    harness.finish();
}

#[test]
fn an_activation_refused_by_a_lower_budget_names_it_and_costs_no_strike() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    let b = plugin("b");
    let c = plugin("c");
    harness.load(&a, 1024);
    harness.load(&b, 1024);
    harness.live(&a, 1);
    harness.live(&b, 2);
    // Both are held, so a 128 MiB budget takes nothing from them and leaves no
    // room for a third maximum-cap instance.
    harness.report(&a, Wait::Call(7));
    harness.report(&b, Wait::Timer(true));
    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        128 << 20,
    );
    harness.load(&c, 1024);

    for id in 10u64..13 {
        harness.activate(&c, id);
    }
    for id in 10u64..13 {
        harness.wait_for_reply(id);
    }
    let reports = harness.reports();
    let refusals: Vec<&Fault> = reports
        .iter()
        .filter_map(|report| match report {
            FromHelper::Fault { plugin, fault } if *plugin == c => Some(fault),
            _ => None,
        })
        .collect();
    assert!(
        refusals.len() >= 3,
        "every refused activation is a fault of its own: {reports:?}"
    );
    for fault in refusals {
        assert!(
            fault.reason.contains("128 MiB") && !fault.reason.contains("256 MiB"),
            "the refusal names the budget in force, not the default: {fault:?}"
        );
    }
    assert!(
        !reports.iter().any(|report| matches!(
            report,
            FromHelper::Status {
                status: PluginStatus::Suspended { .. },
                ..
            }
        )),
        "a refusal that is the helper's limit adds no strike: {reports:?}"
    );
    harness.finish();
}

/// A shorter idle timeout applies to instances that have already run out the
/// old one: `set_limits` wakes the watchdog rather than leaving it to the
/// deadline it was given.
#[test]
fn shortening_the_idle_timeout_evicts_an_already_expired_instance() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 1);
    // Past the millisecond about to be set, and nowhere near the five minutes
    // the watchdog is sleeping on.
    thread::sleep(Duration::from_millis(50));
    harness
        .scheduler
        .set_limits(Duration::from_millis(1), BUDGET);

    // PATIENCE is five seconds, far inside the five-minute deadline the
    // watchdog would otherwise wait out: this waits on the wake.
    harness.wait_log("evict:com.example.a");
    harness.finish();
}

/// Raising the budget makes room; it takes nothing away.
#[test]
fn raising_the_budget_evicts_nothing() {
    let harness = Harness::new(config(1));
    let plugins: Vec<PluginId> = ["a", "b", "c"].iter().map(|name| plugin(name)).collect();
    for (index, name) in plugins.iter().enumerate() {
        harness.load(name, 1024);
        harness.live(name, index as u64 + 1);
    }
    // 192 MiB of caps against 1024 MiB: nothing has to go, and nothing does.
    harness.scheduler.set_limits(
        Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        1024 << 20,
    );
    for (id, name) in [(10u64, &plugins[0]), (11, &plugins[1]), (12, &plugins[2])] {
        harness.send(Message::Command {
            id,
            plugin: name.clone(),
            command: command("still-here"),
        });
    }
    harness.wait_log("command:com.example.c:still-here");
    assert!(!harness.saw_log("evict:"), "{:?}", harness.log());
    harness.finish();
}

/// The dispatch arm for `ToHelper::Limits` snaps whatever the frame carries,
/// so a zero or a number past every step is a rounding question rather than a
/// budget that empties the helper.
#[test]
fn dispatch_snaps_off_step_limits_rather_than_emptying_the_helper() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    let b = plugin("b");
    // Two maximum-cap instances: 128 MiB against the 256 MiB the helper starts
    // with, and exactly what the smallest snapped budget allows.
    harness.load(&a, 1024);
    harness.load(&b, 1024);
    harness.live(&a, 1);
    harness.live(&b, 2);

    for wire in [
        r#"{"t":"limits","memory_mib":0,"idle_minutes":0}"#,
        r#"{"t":"limits","memory_mib":300,"idle_minutes":3}"#,
        r#"{"t":"limits","memory_mib":4294967295,"idle_minutes":4294967295}"#,
    ] {
        let request: ToHelper = serde_json::from_str(wire).expect("a limits frame decodes");
        let ToHelper::Limits {
            memory_mib,
            idle_minutes,
        } = request
        else {
            panic!("`{wire}` decodes to a limits frame");
        };
        // The arm of `host::dispatch`, run as the pipe loop runs it.
        apply_limits(&harness.scheduler, memory_mib, idle_minutes);
    }

    // A budget of zero bytes would evict both; the snapped budgets are 128,
    // 256 and 1024 MiB, and both instances fit even the smallest.
    for (id, name) in [(3u64, &a), (4, &b)] {
        harness.send(Message::Command {
            id,
            plugin: name.clone(),
            command: command("still-here"),
        });
    }
    harness.wait_log("command:com.example.b:still-here");
    assert!(!harness.saw_log("evict:"), "{:?}", harness.log());
    harness.finish();
}

// What a test drives, and what it watches.

/// A worker count, or the machine's own shape when zero.
fn config(workers: usize) -> Config {
    Config {
        workers,
        idle_after: Duration::from_millis(yapfast_plugin_api::limits::IDLE_EVICTION_MS),
        budget_bytes: BUDGET,
    }
}

fn plugin(name: &str) -> PluginId {
    PluginId::parse(&format!("com.example.{name}")).expect("a valid id")
}

fn command(name: &str) -> CommandInvocation {
    CommandInvocation {
        name: name.into(),
        options: serde_json::Map::new(),
        room: None,
    }
}

fn event(label: &str) -> EventEnvelope {
    EventEnvelope {
        kind: EventKind::MessageCreate,
        network: Network::Discord,
        at: 0,
        room: None,
        author: None,
        own: false,
        payload: serde_json::json!({ "label": label }),
    }
}

/// The scheduler under test, with the frames it writes in hand.
struct Harness {
    pipe: Pipe,
    scheduler: Scheduler<Fake>,
    captured: Captured,
    fake: Arc<FakeLog>,
}

impl Harness {
    fn new(config: Config) -> Self {
        let captured = Captured::default();
        // Nothing arrives from a parent in these tests; only what the helper
        // writes matters.
        let pipe = Pipe::new(io::empty(), captured.clone()).expect("the pipe starts");
        let fake = Arc::new(FakeLog::default());
        let scheduler = Scheduler::start(
            Fake {
                calls: Arc::clone(&fake),
            },
            pipe.outbox(),
            pipe.waker(),
            config,
        )
        .expect("the workers start");
        Harness {
            pipe,
            scheduler,
            captured,
            fake,
        }
    }

    fn send(&self, message: Message) {
        self.scheduler.send(message);
    }

    fn load(&self, plugin: &PluginId, memory_pages: u32) {
        self.load_with(plugin, memory_pages, false);
    }

    /// Loads a plugin, saying whether it sits in a hook chain.
    fn load_with(&self, plugin: &PluginId, memory_pages: u32, hooks: bool) {
        self.send(Message::Load {
            spec: LoadSpec {
                plugin: plugin.clone(),
                script: PathBuf::from("/dev/null"),
                script_sha256: String::new(),
                memory_pages,
                state: None,
                hooks,
            },
        });
        self.wait_log(&format!("load:{plugin}"));
    }

    fn activate(&self, plugin: &PluginId, id: u64) {
        self.send(Message::Activate {
            id,
            plugin: plugin.clone(),
            load: None,
        });
    }

    /// Activates a loaded plugin and waits until its instance is up.
    fn live(&self, plugin: &PluginId, id: u64) {
        self.activate(plugin, id);
        self.wait_for_reply(id);
    }

    fn hold(&self, holding: bool) {
        let mut h = lock(&self.fake.holding);
        *h = holding;
        if !holding {
            self.fake.released.notify_all();
        }
    }

    /// Holds the drop of `plugin` at the instant the runtime is told to let
    /// the instance go: the world can move while it is half gone, which is the
    /// moment a test needs to catch. Every other call runs.
    fn hold_drop(&self, plugin: &PluginId) {
        *lock(&self.fake.holding_drop) = Some(format!("evict:{plugin}"));
    }

    fn release_drop(&self) {
        *lock(&self.fake.holding_drop) = None;
        self.fake.dropped.notify_all();
    }

    fn sleep(&self, duration: Duration) {
        *lock(&self.fake.sleep) = duration;
    }

    /// Has every call wait `duration` on a host call first.
    fn held_by_host(&self, duration: Duration) {
        *lock(&self.fake.held) = duration;
    }

    /// What `plugin` answers every hook with.
    fn hook_answer(&self, plugin: &PluginId, outcome: HookOutcome) {
        lock(&self.fake.hook_outcomes).push((plugin.clone(), outcome));
    }

    /// Reports what a guest left the plugin waiting on, through the sink the
    /// scheduler gave the backend: the same path a host call takes, from the
    /// thread running a guest to the account the watchdog and the eviction list
    /// read.
    fn report(&self, plugin: &PluginId, wait: Wait) {
        let sink = lock(&self.fake.waits)
            .clone()
            .expect("the scheduler installs a wait sink when it starts");
        sink(plugin, wait);
    }

    fn trap(&self, call: &str) {
        *lock(&self.fake.traps) = Some(call.to_owned());
    }

    /// Every frame written so far, in order.
    fn frames(&self) -> Vec<Frame> {
        let bytes = lock(&self.captured.0).clone();
        let mut cursor = &bytes[..];
        let mut frames = Vec::new();
        while let Ok(Some(frame)) = read_frame(&mut cursor) {
            frames.push(frame);
        }
        frames
    }

    /// Every report written so far, decoded.
    fn reports(&self) -> Vec<FromHelper> {
        self.frames()
            .into_iter()
            .map(|frame| serde_json::from_slice(&frame.payload).expect("a report decodes"))
            .collect()
    }

    /// Waits until `count` replies have been written: answers to requests, which
    /// is what a test synchronizes on.
    fn wait_replies(&self, count: usize) {
        self.wait_until(|_reports| self.reply_count() >= count);
    }

    fn reply_count(&self) -> usize {
        self.frames()
            .iter()
            .filter(|frame| frame.kind == FrameKind::Reply)
            .count()
    }

    fn wait_for_reply(&self, id: u64) {
        self.wait_until(|_reports| self.frames().iter().any(|frame| frame.id == id));
    }

    fn wait_until(&self, ready: impl Fn(&[FromHelper]) -> bool) -> Vec<FromHelper> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let reports = self.reports();
            if ready(&reports) {
                return reports;
            }
            assert!(
                Instant::now() < deadline,
                "the scheduler never reported it: {reports:?}"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// The calls the fake backend was given, in order.
    fn log(&self) -> Vec<String> {
        lock(&self.fake.calls)
            .iter()
            .map(|entry| entry.call.clone())
            .collect()
    }

    /// The worker threads that made the calls named by `prefix`.
    fn threads_for(&self, prefix: &str) -> Vec<String> {
        let mut threads: Vec<String> = lock(&self.fake.calls)
            .iter()
            .filter(|entry| entry.call.starts_with(prefix))
            .map(|entry| entry.thread.clone())
            .collect();
        threads.sort();
        threads.dedup();
        threads
    }

    /// Says the module writes none of the optional exports.
    fn writes_no_optional_exports(&self) {
        *lock(&self.fake.no_optional_exports) = true;
    }

    /// Whether the backend was asked for `needle` at all.
    fn saw_log(&self, needle: &str) -> bool {
        self.log().iter().any(|call| call.contains(needle))
    }

    fn wait_log(&self, needle: &str) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if self.log().iter().any(|call| call.contains(needle)) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "the backend was never asked for `{needle}`: {:?}",
                self.log()
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn finish(self) {
        let Harness {
            pipe,
            mut scheduler,
            ..
        } = self;
        scheduler.shutdown();
        // The pipe stops writing once nothing holds a sender, so the scheduler
        // goes before it.
        drop(scheduler);
        pipe.finish(None);
    }
}

/// Collects what the pipe's writer produced, so a test can read frames.
#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        lock(&self.0).extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One call the fake was given, and the worker that made it.
struct Entry {
    thread: String,
    call: String,
}

/// What the fake backend records, and what it is told to do.
#[derive(Default)]
struct FakeLog {
    calls: Mutex<Vec<Entry>>,
    /// While set, every call waits here, holding its worker.
    holding: Mutex<bool>,
    released: Condvar,
    /// The call prefix that traps.
    traps: Mutex<Option<String>>,
    /// How long each call takes, to run past a deadline.
    sleep: Mutex<Duration>,
    /// How long each call is held by a host call it waits on, before its own
    /// `sleep`: what a guest's `yf_call` does while Yapfast is slow to answer.
    held: Mutex<Duration>,
    /// Where the runtime would report a guest's waits; the scheduler installs
    /// it, and a test writes through it the way a guest's host call does.
    waits: Mutex<Option<Waits>>,
    /// While set, the drop it names is held where it happens, so a test can
    /// catch the world at the instant the runtime is told to let an instance
    /// go. Every other drop runs.
    holding_drop: Mutex<Option<String>>,
    dropped: Condvar,
    /// Set when the module writes none of the optional exports. Inverted
    /// because `#[derive(Default)]` is what makes this struct, and a test that
    /// says nothing should be the one where the exports are there.
    no_optional_exports: Mutex<bool>,
    /// What a hook answers, by plugin; `Unchanged` for one not named.
    hook_outcomes: Mutex<Vec<(PluginId, HookOutcome)>>,
}

impl FakeLog {
    fn enter(&self, call: String) -> Result<(), Fault> {
        let thread = thread::current().name().unwrap_or("a worker").to_owned();
        lock(&self.calls).push(Entry {
            thread,
            call: call.clone(),
        });
        let held = *lock(&self.held);
        if !held.is_zero() {
            yapfast_plugin_host::backend::answers::holding(|| thread::sleep(held));
        }
        let sleep = *lock(&self.sleep);
        if !sleep.is_zero() {
            thread::sleep(sleep);
        }
        {
            let mut holding = lock(&self.holding);
            while *holding {
                holding = self
                    .released
                    .wait(holding)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
        }
        let traps = lock(&self.traps).clone();
        match traps {
            Some(trap) if call.starts_with(&trap) => Err(Fault {
                kind: FaultKind::Trap,
                reason: format!("`{call}` trapped"),
            }),
            _ => Ok(()),
        }
    }

    fn note(&self, call: String) {
        let thread = thread::current().name().unwrap_or("a worker").to_owned();
        lock(&self.calls).push(Entry { thread, call });
    }

    /// Holds the one drop `call` names until a test releases it.
    fn hold_drop(&self, call: &str) {
        let mut holding = lock(&self.holding_drop);
        while holding.as_deref() == Some(call) {
            holding = self
                .dropped
                .wait(holding)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

/// The runtime, replaced by something that only remembers.
struct Fake {
    calls: Arc<FakeLog>,
}

impl Backend for Fake {
    /// The fake writes every optional export unless a test says otherwise, so
    /// one that hands it an input exercises the call rather than the skip.
    fn has_export(&self, _plugin: &PluginId, _export: &str) -> bool {
        !*lock(&self.calls.no_optional_exports)
    }

    fn load(&self, spec: LoadSpec) -> Result<(), Fault> {
        self.calls.enter(format!("load:{}", spec.plugin))
    }

    fn unload(&self, plugin: &PluginId) {
        self.calls.note(format!("unload:{plugin}"));
    }

    fn activate(&self, plugin: &PluginId) -> Result<Option<String>, Fault> {
        self.calls.enter(format!("activate:{plugin}"))?;
        Ok(None)
    }

    fn deactivate(&self, plugin: &PluginId) -> Result<Option<String>, Fault> {
        self.calls.enter(format!("deactivate:{plugin}"))?;
        Ok(None)
    }

    fn event(&self, plugin: &PluginId, events: &Events) -> Result<(), Fault> {
        let label = events
            .envelopes()
            .first()
            .map(|event| event.payload["label"].as_str().unwrap_or("?").to_owned())
            .unwrap_or_else(|| "none".to_owned());
        self.calls.enter(format!("event:{plugin}:{label}"))
    }

    fn invoke(
        &self,
        plugin: &PluginId,
        function: &str,
        args: &[u8],
    ) -> Result<Option<Vec<u8>>, Fault> {
        self.calls.enter(format!("invoke:{plugin}:{function}"))?;
        Ok(Some(args.to_vec()))
    }

    fn hook(&self, plugin: &PluginId, request: &HookRequest) -> Result<HookOutcome, Fault> {
        self.calls.enter(format!("hook:{plugin}"))?;
        let _ = request;
        let scripted = lock(&self.calls.hook_outcomes)
            .iter()
            .find(|(named, _)| named == plugin)
            .map(|(_, outcome)| outcome.clone());
        Ok(scripted.unwrap_or(HookOutcome::Unchanged))
    }

    fn command(
        &self,
        plugin: &PluginId,
        command: &CommandInvocation,
    ) -> Result<CommandOutcome, Fault> {
        self.calls
            .enter(format!("command:{plugin}:{}", command.name))?;
        Ok(CommandOutcome::None)
    }

    fn answer(&self, plugin: &PluginId, results: &[CallResult]) -> Result<(), Fault> {
        let calls: Vec<String> = results
            .iter()
            .map(|result| result.call.to_string())
            .collect();
        self.calls
            .enter(format!("answer:{plugin}:{}", calls.join(",")))
    }

    fn evict(&self, plugin: &PluginId) {
        let call = format!("evict:{plugin}");
        self.calls.note(call.clone());
        self.calls.hold_drop(&call);
    }

    fn memory_pages(&self, _plugin: &PluginId) -> Option<u32> {
        None
    }

    fn cancel_handle(&self, plugin: &PluginId) -> Option<CancelToken> {
        let plugin = plugin.clone();
        let calls = Arc::clone(&self.calls);
        Some(Arc::new(move || calls.note(format!("cancel:{plugin}"))))
    }

    fn set_wait_sink(&self, waits: Waits) {
        *lock(&self.calls.waits) = Some(waits);
    }
}

/// A reader that never returns, so the pipe's only signal is the scheduler's.
struct Silent;

impl io::Read for Silent {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        loop {
            thread::park();
        }
    }
}

/// The helper is disposable: with nothing left to run it says so, and a fresh
/// one starts on the next activation.
///
/// The last instance's unload is itself a task holding that plugin busily, so
/// the notice has to be given after the worker lets go, not from inside it.
#[test]
fn the_helper_finishes_once_the_last_instance_is_gone() {
    let pipe = Pipe::new(Silent, io::sink()).expect("the pipe starts");
    let fake = Arc::new(FakeLog::default());
    let scheduler = Scheduler::start(
        Fake {
            calls: Arc::clone(&fake),
        },
        pipe.outbox(),
        pipe.waker(),
        config(1),
    )
    .expect("the workers start");

    let plugin = plugin("last");
    scheduler.send(Message::Load {
        spec: LoadSpec {
            plugin: plugin.clone(),
            script: PathBuf::from("/dev/null"),
            script_sha256: String::new(),
            memory_pages: 256,
            state: None,
            hooks: false,
        },
    });
    scheduler.send(Message::Activate {
        id: 1,
        plugin: plugin.clone(),
        load: None,
    });
    let mut waited = Instant::now();
    while !lock(&fake.calls)
        .iter()
        .any(|entry| entry.call == "activate:com.example.last")
    {
        assert!(waited.elapsed() < PATIENCE, "the plugin never activated");
        thread::sleep(Duration::from_millis(10));
        waited = Instant::now();
    }
    scheduler.send(Message::Unload { plugin });

    let (sent, arrived) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let _ = sent.send(pipe.recv());
    });
    match arrived.recv_timeout(PATIENCE) {
        Ok(Signal::Finished) => {}
        Ok(_) => panic!("the helper kept a reason to live after its last instance"),
        Err(_) => panic!("the helper never said it was finished"),
    }
}

/// A background call must not hold the path an interactive send needs.
///
/// The two lanes are only real if the runtime lets two plugins run at once: a
/// locked backend, one call at a time, turns them into one queue whatever the
/// mailboxes say. Two calls of 200 ms each are 400 ms serialised and 200 ms
/// overlapped; the margin is wide enough for a busy machine and narrow enough to
/// fail if the lock comes back.
#[test]
fn a_background_call_does_not_hold_an_interactive_send() {
    let harness = Harness::new(config(2));
    let a = plugin("a");
    let b = plugin("b");
    harness.load(&a, 256);
    harness.load(&b, 256);
    harness.live(&a, 101);
    harness.live(&b, 102);
    harness.sleep(Duration::from_millis(200));

    let started = Instant::now();
    harness.send(Message::Event {
        id: 1,
        plugin: a,
        events: Events::new(&[event("e1")], &[]),
    });
    harness.send(Message::Command {
        id: 2,
        plugin: b,
        command: command("cmd"),
    });
    harness.wait_replies(2);
    let took = started.elapsed();

    assert!(
        took < Duration::from_millis(350),
        "the send waited for the event, which serialises the lanes: {took:?}"
    );
}

#[test]
fn what_a_person_clicked_reaches_the_plugin_that_drew_it() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 101);

    harness.send(Message::Input {
        id: 0,
        plugin: a,
        input: yapfast_plugin_api::message::InputEvent::Menu {
            action: "wave".to_owned(),
            target: "person-1".to_owned(),
            room: None,
            emoji: None,
        },
    });

    // The export is the plugin's own, like a decoration's: only the helper has
    // the instance. Nothing is answered, so this is the whole of it.
    harness.wait_log("invoke:com.example.a:yf_input");
}

#[test]
fn a_plugin_that_didnt_write_yf_input_is_not_called_for_one() {
    let harness = Harness::new(config(1));
    let a = plugin("a");
    harness.load(&a, 256);
    harness.live(&a, 101);
    // A module that exports only the five required ones. Calling an export it
    // doesn't have answers a fault the runtime can't tell from a trap, and
    // discarding a good instance over a click it chose not to hear would be
    // wrong.
    harness.writes_no_optional_exports();

    harness.send(Message::Input {
        id: 0,
        plugin: a.clone(),
        input: yapfast_plugin_api::message::InputEvent::Dismissed {
            slot: "toast".to_owned(),
        },
    });

    // Something that is always called sorts before the assertion, so this is a
    // wait on the scheduler having run the input's job rather than a sleep.
    harness.send(Message::Kick {
        plugin: a,
        timer: None,
    });
    harness.wait_log("activate:com.example.a");
    assert!(
        !harness.saw_log("invoke:com.example.a:yf_input"),
        "a plugin without the export is not called: {:?}",
        harness.log()
    );
}

#[test]
fn plugin_call_refuses_the_exports_the_host_drives() {
    use yapfast_plugin_host::scheduler::callable;
    for function in [
        "yf_event",
        "yf_activate",
        "yf_deactivate",
        "_start",
        "_initialize",
        "",
    ] {
        assert!(!callable(function), "{function}");
    }
    for function in ["lookup", "emoji_for", "call"] {
        assert!(callable(function), "{function}");
    }
}

/// An upload chain: the first plugin to say `hold` is the holder, and a later
/// plugin can't let the hold go. A later plugin that stops the upload outright
/// is the one named for it, so the parent shows whose reason stopped it.
#[test]
fn a_block_after_a_hold_is_named_after_the_plugin_that_blocked() {
    use yapfast_plugin_api::hook::AttachmentPending;
    let harness = Harness::new(config(1));
    let holder = plugin("holder");
    let keeper = plugin("keeper");
    let blocker = plugin("blocker");
    for plugin in [&holder, &keeper, &blocker] {
        harness.load(plugin, 256);
    }
    let attachment = |hold: bool| AttachmentPending {
        room: "room-1".into(),
        name: "photo.png".into(),
        bytes: 1024,
        content_type: None,
        upload: 7,
        hold,
    };
    harness.hook_answer(
        &holder,
        HookOutcome::Changed(HookSubject::Attachment(attachment(true))),
    );
    // The keeper answers with the hold cleared: it can't take another's back.
    harness.hook_answer(
        &keeper,
        HookOutcome::Changed(HookSubject::Attachment(attachment(false))),
    );
    harness.send(Message::Hook {
        blockers: vec![],
        id: 1,
        chain: vec![holder.clone(), keeper],
        request: HookRequest {
            hook: HookKind::AttachmentPreUpload,
            subject: HookSubject::Attachment(attachment(false)),
        },
    });
    let reports = harness.wait_until(|reports| {
        reports
            .iter()
            .any(|report| matches!(report, FromHelper::HookDone { .. }))
    });
    let done = reports
        .iter()
        .find_map(|report| match report {
            FromHelper::HookDone { outcome, by, .. } => Some((outcome.clone(), by.clone())),
            _ => None,
        })
        .expect("the chain answers");
    assert_eq!(done.1.as_ref(), Some(&holder), "the hold is the holder's");
    match done.0 {
        HookOutcome::Changed(HookSubject::Attachment(subject)) => {
            assert!(
                subject.hold,
                "a later plugin can't let go of another's hold"
            );
        }
        other => panic!("a changed attachment, not {other:?}"),
    }

    harness.hook_answer(
        &blocker,
        HookOutcome::Block {
            reason: "not that file".into(),
        },
    );
    harness.send(Message::Hook {
        blockers: vec![],
        id: 2,
        chain: vec![holder, blocker.clone()],
        request: HookRequest {
            hook: HookKind::AttachmentPreUpload,
            subject: HookSubject::Attachment(attachment(false)),
        },
    });
    let reports = harness.wait_until(|reports| {
        reports
            .iter()
            .filter(|report| matches!(report, FromHelper::HookDone { .. }))
            .count()
            >= 2
    });
    let second = reports
        .iter()
        .filter_map(|report| match report {
            FromHelper::HookDone { outcome, by, .. } => Some((outcome.clone(), by.clone())),
            _ => None,
        })
        .nth(1)
        .expect("the second chain answers");
    assert!(
        matches!(second.0, HookOutcome::Block { .. }),
        "the blocker stopped it: {:?}",
        second.0
    );
    assert_eq!(
        second.1.as_ref(),
        Some(&blocker),
        "a block is named after the plugin that said it, not the holder"
    );
    harness.finish();
}
