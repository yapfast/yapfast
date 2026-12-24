//! End-to-end runs of the helper, as the parent runs it: the real binary, the
//! real pipe and the real QuickJS runtime, driven by the frames in
//! [`yapfast_plugin_api::frame`] and [`yapfast_plugin_api::message`].
//!
//! Every test starts `yapfast-plugins run` itself, so a scenario that hangs is
//! that test's problem alone: each wait has a budget, and the child is killed
//! when the test ends, whether it passed or not.
//!
//! The modules are the text fixtures in `testing/plugins/`, which QuickJS
//! compiles at load, so nothing here needs a JavaScript toolchain.

use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;
use tempfile::TempDir;
use yapfast_plugin_api::API_VERSION;
use yapfast_plugin_api::PluginId;
use yapfast_plugin_api::call::HostReturn;
use yapfast_plugin_api::event::{EventEnvelope, EventKind, Network};
use yapfast_plugin_api::frame::{Frame, FrameKind, read_frame, write_frame};
use yapfast_plugin_api::hook::{Draft, HookKind, HookOutcome, HookRequest, HookSubject};
use yapfast_plugin_api::message::{Activation, Fault, FaultKind, FromHelper, ToHelper};

/// How long one scenario may take to say the next thing it must say.
///
/// The slowest step is a deadline being noticed, and the helper's own start
/// budget for that is seconds; compiling a module from cold takes tens of
/// milliseconds. This is generous beside both and still bounds a hung helper.
const BUDGET: Duration = Duration::from_secs(20);

/// The pages a plugin gets unless its scenario needs another number.
const PAGES: u32 = 256;

#[test]
fn the_handshake_is_answered_with_ready() {
    let mut helper = Helper::start("hello");
    helper.send(FrameKind::Hello, 1, &ToHelper::Hello { api: API_VERSION });
    match helper.wait_for(BUDGET, "Ready", |message| {
        matches!(message, FromHelper::Ready { .. })
    }) {
        FromHelper::Ready { api, version, .. } => {
            assert_eq!(api, API_VERSION, "the helper speaks the parent's API");
            assert!(!version.is_empty(), "the helper names its own version");
        }
        other => panic!("expected Ready, got {other:?}"),
    }
}

/// PLAN.md 14: a guest's standard output can't reach the pipe. The helper's
/// The guest has no stdout or environment bindings that could corrupt the pipe.
#[test]
fn a_guests_stdout_never_reaches_the_pipe() {
    let mut helper = Helper::start("stdout");
    let talker = plugin("stdout");
    let script = fixtures().join("stdout.js");
    helper.activate_module(&talker, &script, PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });
    for _ in 0..3 {
        helper.event(&talker, an_event());
        helper.wait_for(BUDGET, "EventDone", |message| {
            matches!(message, FromHelper::EventDone { .. })
        });
    }
    let echo = plugin("echo");
    helper.activate(&echo, "echo.js", PAGES);
    helper.wait_for(
        BUDGET,
        "Activated",
        |message| matches!(message, FromHelper::Activated { plugin, .. } if *plugin == echo),
    );
}

#[test]
fn a_plugin_activates_and_runs_an_event() {
    let mut helper = Helper::start("activate");
    let echo = plugin("echo");
    helper.activate(&echo, "echo.js", PAGES);
    match helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    }) {
        FromHelper::Activated {
            plugin,
            state,
            memory_pages,
        } => {
            assert_eq!(plugin, echo);
            assert_eq!(state, None, "nothing was handed on by a first activation");
            assert!(
                memory_pages > 0 && memory_pages <= PAGES,
                "an active plugin holds at most the pages it asked for, not {memory_pages}"
            );
        }
        other => panic!("expected Activated, got {other:?}"),
    }
    // An event answers nothing, and a well-behaved plugin answers nothing to
    // one: the instance has to survive it. A fault for the event would arrive
    // before the hook's answer, and waiting fails on a fault.
    for _ in 0..3 {
        helper.event(&echo, an_event());
        helper.wait_for(BUDGET, "EventDone", |message| {
            matches!(message, FromHelper::EventDone { .. })
        });
    }
    let id = helper.next_id();
    helper.send(
        FrameKind::Request,
        id,
        &ToHelper::Hook {
            blockers: vec![],
            chain: vec![echo.clone()],
            request: a_hook(),
        },
    );
    match helper.wait_for(BUDGET, "HookDone", |message| {
        matches!(message, FromHelper::HookDone { .. })
    }) {
        FromHelper::HookDone { failures, .. } => {
            assert!(
                failures.is_empty(),
                "the hook after the events ran: {failures:?}"
            );
        }
        other => panic!("expected HookDone, got {other:?}"),
    }
    assert!(
        !helper
            .seen
            .iter()
            .any(|message| matches!(message, FromHelper::Fault { .. })),
        "no fault on the way: {:?}",
        helper.seen
    );
}

/// What a plugin costs reaches the parent: its calls, its processor time and,
/// on Linux, the heap memory its instance holds, counted by the memories the
/// runtime makes for it.
#[test]
fn a_plugins_calls_and_memory_are_told_to_the_parent() {
    let mut helper = Helper::start("usage");
    let echo = plugin("echo");
    helper.activate(&echo, "echo.js", PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });
    for _ in 0..3 {
        helper.event(&echo, an_event());
        helper.wait_for(BUDGET, "EventDone", |message| {
            matches!(message, FromHelper::EventDone { .. })
        });
    }
    // The activation is told at once; the three events inside the same
    // second are told when it is up.
    match helper.wait_for(
        BUDGET,
        "Usage with every call",
        |message| matches!(message, FromHelper::Usage { calls, .. } if *calls >= 3),
    ) {
        FromHelper::Usage {
            plugin,
            memory_bytes,
            ..
        } => {
            assert_eq!(plugin, echo);
            if cfg!(target_os = "linux") {
                let bytes = memory_bytes.expect("Linux measures a plugin's memory");
                assert!(
                    bytes >= 65536 && bytes <= u64::from(PAGES) * 65536 * 2,
                    "an instance holds at least a page of its own, not {bytes}"
                );
            }
        }
        other => panic!("expected Usage, got {other:?}"),
    }
}

/// The repository's sample plugin, built with the SDK, answers every hook the
/// parent can put it in front of without trapping. A module built from an
/// older SDK traps on a subject it doesn't know, which is how a stale
/// `plugin.js` showed itself: its `yf_hook` refused `typing`.
#[test]
fn the_sample_plugin_answers_every_kind_of_hook() {
    use yapfast_plugin_api::hook::{AttachmentPending, TypingPending};
    let mut helper = Helper::start("ping-hooks");
    let ping = plugin("ping");
    let script = repository().join("plugins/ping/plugin.js");
    helper.activate_module(&ping, &script, PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });
    let subjects = [
        (HookKind::MessagePreSend, a_hook().subject),
        (HookKind::MessagePreEdit, a_hook().subject),
        (
            HookKind::TypingPreSend,
            HookSubject::Typing(TypingPending {
                room: "room-1".into(),
            }),
        ),
        (
            HookKind::AttachmentPreUpload,
            HookSubject::Attachment(AttachmentPending {
                room: "room-1".into(),
                name: "cat.png".into(),
                bytes: 1024,
                content_type: Some("image/png".into()),
                upload: 0,
                hold: false,
            }),
        ),
        (
            HookKind::ActivityPrePublish,
            HookSubject::Activity(json!({ "name": "a game" })),
        ),
    ];
    for (hook, subject) in subjects {
        let id = helper.next_id();
        helper.send(
            FrameKind::Request,
            id,
            &ToHelper::Hook {
                blockers: vec![],
                chain: vec![ping.clone()],
                request: HookRequest { hook, subject },
            },
        );
        match helper.wait_for(BUDGET, "HookDone", |message| {
            matches!(message, FromHelper::HookDone { .. })
        }) {
            FromHelper::HookDone { failures, .. } => {
                assert!(failures.is_empty(), "{hook:?}: {failures:?}");
            }
            other => panic!("expected HookDone, got {other:?}"),
        }
    }
}

/// A plugin reads one of its settings inside a hook and gets the value, not
/// `pending`: the guest's `yf_call` waits for the parent's answer within the
/// hook's own deadline. Before, every forwarded call answered `pending` and a
/// SDK's `settings::get` could never return.
#[test]
fn a_setting_read_inside_a_hook_is_answered_in_the_same_call() {
    let mut helper = Helper::start("settings-hook");
    let signer = plugin("signer");
    // The parent's copy of the plugin's settings goes before its module, as
    // the real parent sends it, so the read is answered in the helper and
    // never waits on a round trip that a loaded machine could make late.
    let mut settings = serde_json::Map::new();
    settings.insert("signature".to_owned(), json!("sent from my plugin"));
    let id = helper.next_id();
    helper.send(
        FrameKind::Request,
        id,
        &ToHelper::Kept {
            plugin: signer.clone(),
            settings,
            storage: None,
        },
    );
    helper.activate(&signer, "settings_hook.js", PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });
    let id = helper.next_id();
    helper.send(
        FrameKind::Request,
        id,
        &ToHelper::Hook {
            blockers: vec![],
            chain: vec![signer.clone()],
            request: a_hook(),
        },
    );
    match helper.wait_for(BUDGET, "HookDone", |message| {
        matches!(
            message,
            FromHelper::HookDone { .. } | FromHelper::Call { .. }
        )
    }) {
        FromHelper::HookDone {
            outcome, failures, ..
        } => {
            assert!(failures.is_empty(), "{failures:?}");
            let HookOutcome::Changed(HookSubject::Draft(draft)) = outcome else {
                panic!("the hook answered with its setting: {outcome:?}");
            };
            assert_eq!(draft.body, "sent from my plugin");
        }
        other => panic!("the read was answered in the helper, not sent on: {other:?}"),
    }
}

#[test]
fn a_spinning_activation_is_cancelled() {
    let mut helper = Helper::start("spin");
    let spin = plugin("spin");
    helper.activate(&spin, "spin.js", PAGES);
    let fault = helper.wait_for_fault(BUDGET, FaultKind::Deadline);
    assert_eq!(fault.kind, FaultKind::Deadline);
}

#[test]
fn utf8_conversions_preserve_views_and_obey_the_event_deadline() {
    let mut helper = Helper::start("utf8");
    let id = plugin("utf8");
    helper.activate(&id, "utf8.js", PAGES);
    helper.wait_for(BUDGET, "UTF-8 checks", |message| {
        matches!(message, FromHelper::Activated { .. })
    });
    helper.event(&id, an_event());
    helper.wait_for_fault(BUDGET, FaultKind::Deadline);
    let echo = plugin("echo");
    helper.activate(&echo, "echo.js", PAGES);
    helper.wait_for(
        BUDGET,
        "activation after cancellation",
        |message| matches!(message, FromHelper::Activated { plugin, .. } if *plugin == echo),
    );
}

#[test]
fn utf8_output_counts_towards_the_plugins_page_limit() {
    let mut helper = Helper::start("utf8-memory");
    let path = helper.cache.join("utf8-memory.js");
    std::fs::write(
        &path,
        r#"yapfast.register({ activate() {
            const text = "a".repeat(65536), blocks = [];
            for (let i = 0; i < 80; i++) blocks.push(yapfast.encodeUtf8(text));
        } });"#,
    )
    .unwrap();
    helper.activate_module(&plugin("utf8-memory"), &path, 64);
    helper.wait_for_fault(BUDGET, FaultKind::OutOfMemory);
}

#[test]
fn an_allocation_past_the_page_limit_is_an_out_of_memory_fault() {
    let mut helper = Helper::start("hog");
    let hog = plugin("hog");
    // 64 pages is 4 MiB, and the fixture grows past whatever it is given.
    helper.activate(&hog, "hog.js", 64);
    let fault = helper.wait_for_fault(BUDGET, FaultKind::OutOfMemory);
    assert_eq!(fault.kind, FaultKind::OutOfMemory);
}

#[test]
fn an_error_message_cannot_turn_a_guest_trap_into_an_allocation_failure() {
    let mut helper = Helper::start("trap-message");
    let script = helper.cache.join("error.js");
    std::fs::write(&script, "throw Error('out of memory')").unwrap();
    helper.activate_module(&plugin("error"), &script, PAGES);
    helper.wait_for_fault(BUDGET, FaultKind::Trap);
}

#[test]
fn split_emoji_are_replaced_in_calls_posts_commands_and_hooks() {
    use yapfast_plugin_api::call::{CommandInvocation, CommandOutcome};

    let mut helper = Helper::start("split-emoji");
    let plugin = plugin("split-emoji");
    let script = helper.cache.join("emoji.js");
    std::fs::write(
        &script,
        r#"
        const half = "😀".slice(0, 1);
        yapfast.register({
            command() {
                yapfast.post("ui.toast", { text: half });
                yapfast.call("http.fetch", { url: half });
                return { value: half };
            },
            hook({subject}) {
                return { changed: { draft: { ...subject.draft, body: half } } };
            }
        });
    "#,
    )
    .unwrap();
    helper.activate_module(&plugin, &script, PAGES);
    helper.wait_for(BUDGET, "activation", |m| {
        matches!(m, FromHelper::Activated { .. })
    });
    let id = helper.next_id();
    helper.send(
        FrameKind::Request,
        id,
        &ToHelper::Command {
            plugin: plugin.clone(),
            command: CommandInvocation {
                name: "test".into(),
                options: Default::default(),
                room: None,
            },
        },
    );
    for (method, key) in [("ui.toast", "text"), ("http.fetch", "url")] {
        let FromHelper::Call { request, .. } =
            helper.wait_for(BUDGET, method, |m| matches!(m, FromHelper::Call { .. }))
        else {
            unreachable!()
        };
        assert_eq!(request.method, method);
        assert_eq!(request.payload[key], "�");
    }
    assert_eq!(helper.command_done(), CommandOutcome::Value(json!("�")));
    let id = helper.next_id();
    helper.send(
        FrameKind::Request,
        id,
        &ToHelper::Hook {
            chain: vec![plugin],
            blockers: vec![],
            request: a_hook(),
        },
    );
    let FromHelper::HookDone {
        outcome: HookOutcome::Changed(HookSubject::Draft(draft)),
        failures,
        ..
    } = helper.wait_for(BUDGET, "hook", |m| matches!(m, FromHelper::HookDone { .. }))
    else {
        panic!("expected a changed draft")
    };
    assert!(failures.is_empty());
    assert_eq!(draft.body, "�");
}

#[test]
fn a_trap_is_a_trap_fault() {
    let mut helper = Helper::start("trap");
    let trapped = plugin("trap");
    helper.activate(&trapped, "trap.js", PAGES);
    let fault = helper.wait_for_fault(BUDGET, FaultKind::Trap);
    assert_eq!(fault.kind, FaultKind::Trap);
}

#[test]
fn a_plugin_that_refuses_to_activate_is_a_fault() {
    let mut helper = Helper::start("bad-activate");
    let bad = plugin("bad-activate");
    helper.activate(&bad, "bad_activate.js", PAGES);
    let fault = helper.wait_for_fault(BUDGET, FaultKind::ActivateFailed);
    assert_eq!(fault.kind, FaultKind::ActivateFailed);
}

#[test]
fn a_guest_call_reaches_the_parent_and_is_answered() {
    let mut helper = Helper::start("call");
    let slow = plugin("slow-host");
    let other = plugin("other");
    helper.activate(&slow, "slow_host.js", PAGES);
    helper.activate(&other, "bad_answer.js", PAGES);
    for _ in [&slow, &other] {
        helper.wait_for(BUDGET, "Activated", |message| {
            matches!(message, FromHelper::Activated { .. })
        });
    }

    // The fixture's handler asks for a URL, which cannot be answered from
    // inside the helper, so the call travels to the parent.
    helper.event(&slow, an_event());
    let (id, message) = helper.wait_for_frame(BUDGET, "Call", |message| {
        matches!(message, FromHelper::Call { .. })
    });
    let call = match message {
        FromHelper::Call {
            plugin,
            call,
            request,
        } => {
            assert_eq!(plugin, slow);
            assert!(call > 0, "a host call has the id its answer names");
            assert_eq!(request.method, "http.fetch");
            assert_eq!(
                request.payload["url"], "https://api.example.com/version",
                "the fixture's own request reaches the parent"
            );
            call
        }
        other => panic!("expected Call, got {other:?}"),
    };

    // While that answer is missing, another plugin still runs, because nothing
    // is waiting on the parent.
    helper.event(&other, an_event());
    helper.wait_for(BUDGET, "EventDone", |message| {
        matches!(message, FromHelper::EventDone { .. })
    });

    // The answer reaches the guest as a later event, and the instance takes it
    // without faulting.
    helper.send(
        FrameKind::Reply,
        id,
        &ToHelper::Return {
            plugin: slow.clone(),
            // The id the guest was told to expect the answer under.
            call,
            answer: HostReturn::Pending {
                tag: "lookup".into(),
            },
        },
    );
    helper.event(&slow, an_event());
    helper.wait_for(BUDGET, "EventDone", |message| {
        matches!(message, FromHelper::EventDone { .. })
    });
}

/// A method the helper once answered `unsupported` for, though the app has it:
/// the table of forwarded names left `ui.set_slot` out, so no guest could draw
/// anything in a slot however finished the parent's side was. A check on that
/// table alone would not prove the call travels, which is what this does.
#[test]
fn a_ui_call_reaches_the_parent_rather_than_answering_unsupported() {
    let mut helper = Helper::start("ui-slot");
    let slots = plugin("slots");
    let folder = tempfile::tempdir_in(&helper.cache).unwrap();
    let module = asking_for(
        &folder,
        r#"{"method":"ui.set_slot","payload":{"slot":"banner","tree":{}}}"#,
    );
    helper.activate_module(&slots, &module, PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });

    helper.event(&slots, an_event());
    // The call is sent while the guest is still inside its event handler, and an
    // `unsupported` answer is one the guest takes and finishes with, so by the
    // time the event is done the call has either gone out or never will. It
    // does not follow that it arrives first: a call travels through the pipe's
    // relay thread and `EventDone` straight to the writer, so on a loaded
    // machine the relay can be scheduled after the writer has sent both. Once
    // the event is done, the test waits for the call itself.
    helper.wait_for(BUDGET, "EventDone", |message| {
        matches!(message, FromHelper::EventDone { .. })
    });
    let early = helper
        .seen
        .iter()
        .position(|message| matches!(message, FromHelper::Call { .. }));
    let forwarded = match early {
        Some(at) => helper.seen.remove(at),
        None => helper.wait_for(
            BUDGET,
            "the `ui.set_slot` call, which a helper that answers it `unsupported` never sends",
            |message| matches!(message, FromHelper::Call { .. }),
        ),
    };
    match forwarded {
        FromHelper::Call {
            plugin,
            call,
            request,
        } => {
            assert_eq!(plugin, slots);
            assert!(call > 0, "a host call has the id its answer names");
            assert_eq!(
                request.method, "ui.set_slot",
                "a name this build forwards reaches the parent"
            );
            assert_eq!(
                request.payload["slot"], "banner",
                "the request's own payload reaches the parent"
            );
        }
        other => panic!("expected the `ui.set_slot` call, got {other:?}"),
    }
}

#[test]
fn drawing_replies_keep_the_requested_keys_and_cannot_rewrite_code() {
    let mut helper = Helper::start("drawing");
    let script = helper.cache.join("drawing.js");
    std::fs::write(
        &script,
        r#"
        yapfast.register({
            identity(p) { return { display_name: p.name + "@" + p.server }; },
            member_decorate(m) { return { text: m.role_names[0] }; },
            code_block(b) {
                return [{text: b.language === "rs" ? b.text : "wrong", tone: "keyword"}];
            }
        });
    "#,
    )
    .unwrap();
    let plugin = plugin("drawing");
    helper.activate_module(&plugin, &script, PAGES);
    helper.wait_for(BUDGET, "activation", |msg| {
        matches!(msg, FromHelper::Activated { .. })
    });

    let mut draw = |kind: &str, request: serde_json::Value| {
        let id = helper.next_id();
        let message =
            serde_json::from_value(json!({"t":kind, "plugin":plugin, "request":request})).unwrap();
        helper.send(FrameKind::Request, id, &message);
        let (reply, result) = helper.wait_for_frame(BUDGET, kind, |msg| {
            matches!(
                msg,
                FromHelper::Identity { .. }
                    | FromHelper::MemberDecorated { .. }
                    | FromHelper::CodeBlock { .. }
                    | FromHelper::Decorated { .. }
            )
        });
        assert_eq!(reply, id);
        result
    };
    let identity = draw(
        "identity",
        json!({"person":"p","name":"Ada","server":"s","own":false}),
    );
    assert!(
        matches!(identity, FromHelper::Identity { person, server: Some(server), identity: Some(value), .. }
        if person == "p" && server == "s" && value.display_name.as_deref() == Some("Ada@s"))
    );
    let member = draw(
        "decorate_member",
        json!({"member":"p","room":"r","name":"Ada","own":false,"bot":false,"role_names":["Dev"]}),
    );
    assert!(
        matches!(member, FromHelper::MemberDecorated { member, badge: Some(value), .. }
        if member == "p" && value["text"] == "Dev")
    );
    // A missing handler gives a plain row without taking the plugin down.
    let row = draw(
        "decorate",
        json!({"room":"r","message":"m","author":"p","body":"hello","own":false}),
    );
    assert!(matches!(row, FromHelper::Decorated { message, tree: None, .. } if message == "m"));
    for (language, valid) in [("txt", false), ("rs", true)] {
        let code = draw(
            "code_block",
            json!({"block":"hash","language":language,"text":"café"}),
        );
        assert!(matches!(code, FromHelper::CodeBlock { block, spans, .. }
            if block == "hash" && spans.is_some() == valid));
    }
}

/// The Showcase sample, through the real helper: its decoration carries a
/// line, marks and a card, and each of its commands sends the call it is for —
/// its own sound by asset name, the save dialog, the call's state and its
/// assets — to the parent, which is where each is checked and answered.
#[test]
fn the_showcase_decorates_and_its_new_calls_reach_the_parent() {
    let mut helper = Helper::start("showcase");
    let showcase = plugin("showcase");
    let module = fixtures().join("showcase").join("plugin.js");
    helper.activate_module(&showcase, &module, PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });

    let id = helper.next_id();
    helper.send(
        FrameKind::Request,
        id,
        &ToHelper::Decorate {
            plugin: showcase.clone(),
            request: yapfast_plugin_api::message::DecorateRequest {
                room: "room-1".into(),
                message: "message-1".into(),
                author: "person-1".into(),
                body: "the Showcase plugin".into(),
                own: false,
                pinned: false,
                stickers: Vec::new(),
                ..Default::default()
            },
        },
    );
    let decorated = helper.wait_for(BUDGET, "Decorated", |message| {
        matches!(message, FromHelper::Decorated { .. })
    });
    let FromHelper::Decorated {
        tree,
        annotation,
        marks,
        ..
    } = decorated
    else {
        unreachable!("waited for a decoration");
    };
    assert!(tree.is_some(), "a card");
    let annotation = yapfast_plugin_api::message::Annotation::check(
        annotation.as_ref().expect("a line under the text"),
    )
    .expect("a line Yapfast draws");
    assert_eq!(annotation.tone, "accent");
    let marks = yapfast_plugin_api::message::Mark::check_all(marks.as_ref().expect("marks"))
        .expect("marks Yapfast draws");
    assert_eq!(marks.len(), 2);

    for (command, method) in [
        ("showcase-play", "audio.play"),
        ("showcase-file", "files.save"),
        ("showcase-call", "voice.state"),
        ("showcase-list", "assets.list"),
    ] {
        let id = helper.next_id();
        helper.send(
            FrameKind::Request,
            id,
            &ToHelper::Command {
                plugin: showcase.clone(),
                command: yapfast_plugin_api::call::CommandInvocation {
                    name: command.into(),
                    options: serde_json::Map::new(),
                    room: None,
                },
            },
        );
        let called = helper.wait_for(BUDGET, method, |message| {
            matches!(message, FromHelper::Call { .. })
        });
        let FromHelper::Call { request, .. } = called else {
            unreachable!("waited for a call");
        };
        assert_eq!(request.method, method, "/{command}");
        if method == "audio.play" {
            assert_eq!(request.payload["asset"], "beep", "by its asset's name");
        }
        helper.command_done();
    }
}

/// The Controls sample, through the real helper: it draws its buttons when it
/// starts, a keybind or a button becomes the Spotify call it names, Share
/// sends its own asset in the conversation the button was under, and
/// `spotify_state` turns Pause into Play.
#[test]
fn the_controls_sample_turns_keys_and_buttons_into_its_calls() {
    let mut helper = Helper::start("controls");
    let controls = plugin("controls");
    let module = fixtures().join("controls").join("plugin.js");
    helper.activate_module(&controls, &module, PAGES);
    let mut drawn = Vec::new();
    for _ in 0..2 {
        let FromHelper::Call { request, .. } = helper.wait_for(BUDGET, "ui.set_slot", |message| {
            matches!(message, FromHelper::Call { .. })
        }) else {
            unreachable!("waited for a call");
        };
        assert_eq!(request.method, "ui.set_slot");
        drawn.push(
            request.payload["slot"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        );
    }
    drawn.sort();
    assert_eq!(drawn, ["composer", "voice.panel"]);

    let mut ask = |input: yapfast_plugin_api::message::InputEvent| {
        let id = helper.next_id();
        helper.send(
            FrameKind::Request,
            id,
            &ToHelper::Input {
                plugin: controls.clone(),
                input,
            },
        );
        let FromHelper::Call { request, .. } = helper.wait_for(BUDGET, "a call", |message| {
            matches!(message, FromHelper::Call { .. })
        }) else {
            unreachable!("waited for a call");
        };
        request
    };
    let keybind = |action: &str| yapfast_plugin_api::message::InputEvent::Keybind {
        action: action.into(),
    };
    assert_eq!(ask(keybind("next")).method, "spotify.next");
    assert_eq!(ask(keybind("back")).method, "spotify.previous");
    assert_eq!(ask(keybind("toggle")).method, "spotify.pause");
    // Paused, the middle button reads Play.
    let FromHelper::Call { request, .. } = helper.wait_for(BUDGET, "the panel again", |message| {
        matches!(message, FromHelper::Call { .. })
    }) else {
        unreachable!("waited for a call");
    };
    assert_eq!(request.method, "ui.set_slot");
    assert!(
        request.payload.to_string().contains("\"Play\""),
        "{}",
        request.payload
    );
    let mut ask = |input: yapfast_plugin_api::message::InputEvent| {
        let id = helper.next_id();
        helper.send(
            FrameKind::Request,
            id,
            &ToHelper::Input {
                plugin: controls.clone(),
                input,
            },
        );
        let FromHelper::Call { request, .. } = helper.wait_for(BUDGET, "a call", |message| {
            matches!(message, FromHelper::Call { .. })
        }) else {
            unreachable!("waited for a call");
        };
        request
    };
    let shared = ask(yapfast_plugin_api::message::InputEvent::Widget {
        slot: "composer".into(),
        id: "share".into(),
        value: String::new(),
        subject: "room-7".into(),
    });
    assert_eq!(shared.method, "messages.attach");
    assert_eq!(shared.payload["room"], "room-7");
    assert_eq!(shared.payload["attachments"][0]["asset"], "logo");

    // Spotify says it plays again: the middle button reads Pause.
    helper.event(
        &controls,
        EventEnvelope {
            kind: yapfast_plugin_api::event::EventKind::SpotifyState,
            network: yapfast_plugin_api::event::Network::Discord,
            at: 0,
            room: None,
            author: None,
            own: true,
            payload: serde_json::json!({ "playing": true, "track": "Song" }),
        },
    );
    let FromHelper::Call { request, .. } = helper.wait_for(BUDGET, "the panel again", |message| {
        matches!(message, FromHelper::Call { .. })
    }) else {
        unreachable!("waited for a call");
    };
    assert!(
        request.payload.to_string().contains("\"Pause\""),
        "{}",
        request.payload
    );
}

#[test]
fn a_hook_that_answers_nonsense_fails_open() {
    let mut helper = Helper::start("bad-answer");
    let bad = plugin("bad-answer");
    helper.activate(&bad, "bad_answer.js", PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });
    let id = helper.next_id();
    helper.send(
        FrameKind::Request,
        id,
        &ToHelper::Hook {
            blockers: vec![],
            chain: vec![bad.clone()],
            request: a_hook(),
        },
    );
    // The answer that isn't a HookOutcome is a fault against the plugin, and
    // the chain answers as if it had said nothing.
    let fault = helper.wait_for_fault(BUDGET, FaultKind::BadAnswer);
    assert_eq!(fault.kind, FaultKind::BadAnswer);
    match helper.wait_for(BUDGET, "HookDone", |message| {
        matches!(message, FromHelper::HookDone { .. })
    }) {
        FromHelper::HookDone {
            outcome,
            failures,
            by,
        } => {
            assert_eq!(
                outcome,
                HookOutcome::Unchanged,
                "a hook that fails leaves the draft as it was"
            );
            assert!(by.is_none(), "a chain nobody answered into has no answerer");
            assert_eq!(failures.len(), 1, "the failure is reported, not hidden");
            assert_eq!(failures[0].0, bad);
            assert_eq!(failures[0].1.kind, FaultKind::BadAnswer);
        }
        other => panic!("expected HookDone, got {other:?}"),
    }
}

/// A hook whose plugin never returns is cancelled at that plugin's own budget,
/// not at the chain's and not at an activation's: it is what a person typing
/// waits for, so it is the one deadline worth measuring.
///
/// The chain answers as if the plugin had said nothing, which is the fail-open
/// the contract promises, and the helper is still serving afterwards: a helper
/// that a hang took with it would be no better than a delay.
#[test]
fn a_hung_hook_is_cancelled_and_the_chain_answers_without_it() {
    let mut helper = Helper::start("hung-hook");
    let hung = plugin("hung-hook");
    helper.activate(&hung, "spin_hook.js", PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });

    let started = Instant::now();
    let id = helper.next_id();
    helper.send(
        FrameKind::Request,
        id,
        &ToHelper::Hook {
            blockers: vec![],
            chain: vec![hung.clone()],
            request: a_hook(),
        },
    );
    // The instance is thrown away first, because it stopped wherever the cancel
    // found it, and then the chain answers without it.
    let fault = helper.wait_for(BUDGET, "the deadline fault", |message| {
        matches!(message, FromHelper::Fault { .. })
    });
    let FromHelper::Fault { fault, .. } = fault else {
        unreachable!("the predicate matched a fault")
    };
    assert_eq!(fault.kind, FaultKind::Deadline);
    match helper.wait_for(BUDGET, "HookDone", |message| {
        matches!(message, FromHelper::HookDone { .. })
    }) {
        FromHelper::HookDone {
            outcome, failures, ..
        } => {
            assert_eq!(
                outcome,
                HookOutcome::Unchanged,
                "a plugin that ran late has no opinion on the draft"
            );
            assert_eq!(failures.len(), 1, "and the failure is reported");
            assert_eq!(failures[0].0, hung);
            assert_eq!(failures[0].1.kind, FaultKind::Deadline);
        }
        other => panic!("expected HookDone, got {other:?}"),
    }
    let took = started.elapsed();
    assert!(
        took < Duration::from_millis(100),
        "a hung plugin costs its own 25 ms, not the chain's 100 and not an \
         activation's: this took {took:?}"
    );
    // Still serving: the process outlives the plugin that hung in it.
    helper.event(&hung, an_event());
    helper.wait_for(BUDGET, "EventDone", |message| {
        matches!(message, FromHelper::EventDone { .. })
    });
}

/// Limitless Screenshare on test12, Windows: every Go live faulted the plugin
/// with "yf_input: timeout". Its input handler calls `voice.go_live`, which
/// the guest waits for; Yapfast answered late (a person answering the screen
/// question, a busy window), so the wait ran to 3 ms before the input's 250 ms
/// deadline, and a Windows timer wakes a waiting thread on its 15.6 ms tick:
/// the guest was back in its own code after the deadline, the watchdog
/// cancelled it, and the plugin was faulted for the host's lateness.
///
/// The fixture does 10 ms of its own work once the wait gives up, which is the
/// same lateness on any system. The parent answers only after 600 ms. The time
/// the guest spends held by a host call isn't its own, so nothing faults, and
/// the instance takes the next input.
#[test]
fn a_late_host_answer_never_faults_the_input_waiting_for_it() {
    // Unstretched: the 250 ms an input gets is what this is about.
    let mut helper = Helper::start_with_slack("late-input", 1);
    let late = plugin("late-input");
    helper.activate(&late, "late_input.js", PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });
    let input = || yapfast_plugin_api::message::InputEvent::Widget {
        slot: "dialog".into(),
        id: "golive".into(),
        value: String::new(),
        subject: String::new(),
    };
    for _ in 0..2 {
        let id = helper.next_id();
        helper.send(
            FrameKind::Request,
            id,
            &ToHelper::Input {
                plugin: late.clone(),
                input: input(),
            },
        );
        let (frame, message) = helper.wait_for_frame(BUDGET, "voice.go_live", |message| {
            matches!(message, FromHelper::Call { .. })
        });
        let FromHelper::Call { call, request, .. } = message else {
            unreachable!("waited for a call");
        };
        assert_eq!(request.method, "voice.go_live");
        // Yapfast answers well past the input's deadline. A fault in the
        // meantime fails the wait below.
        let answered = Instant::now() + Duration::from_millis(600);
        helper.quiet_until(answered);
        helper.send(
            FrameKind::Reply,
            frame,
            &ToHelper::Return {
                plugin: late.clone(),
                call,
                answer: HostReturn::Ok(json!(true)),
            },
        );
    }
    // The late answers reach the same instance in a batch, and it still runs.
    helper.event(&late, an_event());
    helper.wait_for(BUDGET, "EventDone", |message| {
        matches!(message, FromHelper::EventDone { .. })
    });
}

/// What JSON costs a hook round trip, for plan §10.2: the exchange through the
/// pipe, the scheduler and QuickJS, against encoding and decoding the same two
/// messages. MessagePack is only worth adding if JSON is over a fifth of it.
///
/// It is a test rather than a benchmark so that it runs where the rest do: the
/// numbers are printed for `--nocapture`, and the assertion is the plan's own
/// threshold, loose enough that a busy machine can't fail it.
#[test]
fn the_json_in_a_hook_is_a_small_part_of_the_round_trip() {
    const SAMPLES: u32 = 200;

    let mut helper = Helper::start("json-cost");
    let echo = plugin("json-cost");
    helper.activate(&echo, "echo.js", PAGES);
    helper.wait_for(BUDGET, "Activated", |message| {
        matches!(message, FromHelper::Activated { .. })
    });

    // The JSON a hook costs both sides: the parent writes the request and reads
    // the answer, and the helper reads the request and writes the answer.
    let request = ToHelper::Hook {
        blockers: vec![],
        chain: vec![echo.clone()],
        request: a_hook(),
    };
    let answer = FromHelper::HookDone {
        outcome: HookOutcome::Unchanged,
        failures: Vec::new(),
        by: None,
    };
    let json = {
        let started = Instant::now();
        for _ in 0..SAMPLES {
            let payload = serde_json::to_vec(&request).expect("a request is JSON");
            let read: ToHelper = serde_json::from_slice(&payload).expect("it reads back");
            let payload = serde_json::to_vec(&answer).expect("an answer is JSON");
            let read_answer: FromHelper = serde_json::from_slice(&payload).expect("it reads back");
            std::hint::black_box((read, read_answer));
        }
        started.elapsed() / SAMPLES
    };

    // The exchange itself, one hook at a time, each answered before the next.
    let round_trip = {
        let started = Instant::now();
        for _ in 0..SAMPLES {
            let id = helper.next_id();
            helper.send(
                FrameKind::Request,
                id,
                &ToHelper::Hook {
                    blockers: vec![],
                    chain: vec![echo.clone()],
                    request: a_hook(),
                },
            );
            helper.wait_for(BUDGET, "HookDone", |message| {
                matches!(message, FromHelper::HookDone { .. })
            });
        }
        started.elapsed() / SAMPLES
    };

    let share = json.as_secs_f64() / round_trip.as_secs_f64();
    println!(
        "a hook's round trip: {round_trip:?} per exchange, JSON {json:?} of it, {:.1}%",
        share * 100.0
    );
    assert!(
        share < 0.2,
        "MessagePack is worth it only past 20% of a hook (plan §10.2), and JSON is \
         {:.1}% of {round_trip:?}",
        share * 100.0
    );
}

#[test]
fn shutdown_ends_the_process() {
    let mut helper = Helper::start("shutdown");
    helper.send(FrameKind::Hello, 1, &ToHelper::Hello { api: API_VERSION });
    helper.wait_for(BUDGET, "Ready", |message| {
        matches!(message, FromHelper::Ready { .. })
    });
    let id = helper.next_id();
    helper.send(FrameKind::Request, id, &ToHelper::Shutdown);
    match helper.wait_for(BUDGET, "Bye", |message| {
        matches!(message, FromHelper::Bye { .. })
    }) {
        FromHelper::Bye { reason } => assert!(!reason.is_empty(), "a Bye says why"),
        other => panic!("expected Bye, got {other:?}"),
    }
    helper.wait_for_close(BUDGET);
    let status = helper.reap(BUDGET);
    assert!(
        status.success(),
        "a shutdown is a clean exit, not {status:?}"
    );
}

/// A plugin of the scenarios' own naming, under a namespace nothing else uses.
fn plugin(name: &str) -> PluginId {
    PluginId::parse(&format!("com.example.{name}")).expect("a valid plugin id")
}

/// Resolve the drive as well as the directory before passing paths to a
/// Windows worker. Its development folder can be on another drive.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository")
}

fn fixtures() -> PathBuf {
    repository().join("testing/plugins")
}

/// A guest that makes the requested host call on each event.
fn asking_for(folder: &TempDir, request: &str) -> PathBuf {
    let module = folder.path().join("request.js");
    std::fs::write(&module, format!("yapfast.register({{ event() {{ const q = {request}; yapfast.call(q.method, q.payload); }} }});")).unwrap();
    module
}

/// The event every scenario sends.
fn an_event() -> EventEnvelope {
    EventEnvelope {
        kind: EventKind::MessageCreate,
        network: Network::Discord,
        at: 1,
        room: Some("room-1".into()),
        author: None,
        own: false,
        payload: json!({ "body": "hi" }),
    }
}

/// A message about to be sent, as a hook sees it.
fn a_hook() -> HookRequest {
    HookRequest {
        hook: HookKind::MessagePreSend,
        subject: HookSubject::Draft(Draft {
            room: "room-1".into(),
            body: "hi".into(),
            reply_to: None,
            attachments: Vec::new(),
            reply_ping: None,
            ..Default::default()
        }),
    }
}

/// A helper process, the pipe to it, and what it has said so far.
struct Helper {
    child: Child,
    stdin: ChildStdin,
    /// The frames a reader thread took off the helper's stdout.
    frames: Receiver<Frame>,
    /// Every message received so far, so a failure can say what the helper did
    /// instead of what the test wanted.
    seen: Vec<FromHelper>,
    next: u64,
    cache: PathBuf,
}

impl Helper {
    /// Each worker reads the repository and a private fixture folder.
    fn start(name: &str) -> Helper {
        Helper::start_with_slack(name, 4)
    }

    /// [`Helper::start`] with the budgets stretched by `slack` (1 is as Yapfast
    /// runs them), for a test about the budgets themselves.
    fn start_with_slack(name: &str, slack: u32) -> Helper {
        let cache = std::env::temp_dir().join(format!("yapfast-plugins-e2e/{name}"));
        let _ = std::fs::remove_dir_all(&cache);
        std::fs::create_dir_all(&cache).expect("a cache directory for the helper");
        let mut child = Command::new(env!("CARGO_BIN_EXE_yapfast-plugins"))
            .arg("run")
            .arg("--store")
            .arg(repository())
            .arg("--dev")
            .arg(&cache)
            // A plugin's own budgets (250 ms for an input) are wall clock; on
            // a machine compiling beside the tests a first call misses them.
            // Four times them still ends a hung call well inside BUDGET.
            .env("YAPFAST_PLUGINS_TEST_SLACK", slack.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // The helper's own lines go to stderr; inheriting them puts them in
            // the test's output instead of filling a pipe nobody drains.
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the helper binary starts");
        let stdin = child.stdin.take().expect("the helper's stdin is piped");
        let stdout = child.stdout.take().expect("the helper's stdout is piped");
        // One thread reads every frame, and the test waits on the channel with
        // a budget: a helper that stops talking must not stop the test.
        let (sender, frames) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(frame)) = read_frame(&mut reader) {
                if sender.send(frame).is_err() {
                    return;
                }
            }
        });
        Helper {
            child,
            stdin,
            frames,
            seen: Vec::new(),
            next: 1,
            cache,
        }
    }

    // A host call goes through the relay while the command answer goes
    // straight to the writer. Either can arrive first.
    fn command_done(&mut self) -> yapfast_plugin_api::call::CommandOutcome {
        let done = |m: &FromHelper| matches!(m, FromHelper::CommandDone { .. });
        let message = match self.seen.iter().position(done) {
            Some(at) => self.seen.remove(at),
            None => self.wait_for(BUDGET, "CommandDone", done),
        };
        let FromHelper::CommandDone { outcome, .. } = message else {
            unreachable!()
        };
        outcome
    }

    /// The id for the next request this test sends.
    fn next_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Writes one frame, and flushes it.
    fn send(&mut self, kind: FrameKind, id: u64, message: &ToHelper) {
        let payload = serde_json::to_vec(message).expect("a ToHelper is JSON");
        write_frame(&mut self.stdin, &Frame::new(kind, id, payload))
            .expect("the helper's pipe takes a frame");
    }

    /// Asks the helper to instantiate and activate a plugin whose module is a
    /// file the test wrote, rather than a fixture by name.
    ///
    /// Loading and activating are one phase, which is why the request carries
    /// both.
    fn activate_module(&mut self, plugin: &PluginId, script: &Path, memory_pages: u32) -> u64 {
        let id = self.next_id();
        self.send(
            FrameKind::Request,
            id,
            &ToHelper::Activate {
                plugin: plugin.clone(),
                load: Some(Activation {
                    script: script.to_path_buf(),
                    script_sha256: script_digest(script),
                    memory_pages,
                    state: None,
                    hooks: false,
                }),
            },
        );
        id
    }

    /// Activates one of the fixtures, giving it its module in the same request.
    fn activate(&mut self, plugin: &PluginId, fixture: &str, memory_pages: u32) {
        let script = fixtures().join(fixture).with_extension("js");
        self.activate_module(plugin, &script, memory_pages);
    }

    /// Reactivate a plugin whose package the helper already has.
    fn activate_loaded(&mut self, plugin: &PluginId) {
        let id = self.next_id();
        self.send(
            FrameKind::Request,
            id,
            &ToHelper::Activate {
                plugin: plugin.clone(),
                load: None,
            },
        );
    }

    /// Sends one event as a request, which is answered with `EventDone`.
    fn event(&mut self, plugin: &PluginId, event: EventEnvelope) {
        let id = self.next_id();
        self.send(
            FrameKind::Request,
            id,
            &ToHelper::Event {
                plugin: plugin.clone(),
                events: vec![event],
                topics: Vec::new(),
            },
        );
    }

    /// Waits for the first message the predicate accepts, with its frame id.
    ///
    /// Anything else the helper says is passed over, except a fault: a scenario
    /// that faults while the test waits for something else has already failed,
    /// and saying so beats waiting out the budget.
    fn wait_for_frame(
        &mut self,
        budget: Duration,
        what: &str,
        mut wanted: impl FnMut(&FromHelper) -> bool,
    ) -> (u64, FromHelper) {
        let deadline = Instant::now() + budget;
        loop {
            let frame = match self
                .frames
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) => {
                    panic!(
                        "waiting for {what}, the helper said nothing; it had said {:?}",
                        self.seen
                    )
                }
                Err(RecvTimeoutError::Disconnected) => {
                    panic!(
                        "waiting for {what}, the helper closed its pipe; it had said {:?}",
                        self.seen
                    )
                }
            };
            let message: FromHelper = match serde_json::from_slice(&frame.payload) {
                Ok(message) => message,
                Err(error) => panic!(
                    "waiting for {what}, a {:?} frame wasn't a FromHelper: {error}; payload {}",
                    frame.kind,
                    String::from_utf8_lossy(&frame.payload)
                ),
            };
            if wanted(&message) {
                return (frame.id, message);
            }
            if let FromHelper::Fault { plugin, fault } = &message {
                panic!(
                    "waiting for {what}, `{plugin}` faulted: {:?} ({}); the helper said {:?}",
                    fault.kind, fault.reason, self.seen
                );
            }
            self.seen.push(message);
        }
    }

    /// Reads what the helper says until `until`, failing on a fault.
    fn quiet_until(&mut self, until: Instant) {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            match self.frames.recv_timeout(left) {
                Ok(frame) => {
                    let Ok(message) = serde_json::from_slice::<FromHelper>(&frame.payload) else {
                        continue;
                    };
                    if let FromHelper::Fault { plugin, fault } = &message {
                        panic!(
                            "`{plugin}` faulted: {:?} ({}); the helper said {:?}",
                            fault.kind, fault.reason, self.seen
                        );
                    }
                    self.seen.push(message);
                }
                Err(RecvTimeoutError::Timeout) => return,
                Err(RecvTimeoutError::Disconnected) => {
                    panic!("the helper closed its pipe; it had said {:?}", self.seen)
                }
            }
        }
    }

    /// Waits for the first message the predicate accepts.
    fn wait_for(
        &mut self,
        budget: Duration,
        what: &str,
        wanted: impl FnMut(&FromHelper) -> bool,
    ) -> FromHelper {
        self.wait_for_frame(budget, what, wanted).1
    }

    /// Waits for a fault of `kind`.
    ///
    /// A fault caused by a request is reported on its own, so that the plugin's
    /// page shows it even when nobody waits, and answered to the request too;
    /// the reported one is where the kind belongs, so this reads until it finds
    /// it and fails with whatever kind came instead.
    fn wait_for_fault(&mut self, budget: Duration, kind: FaultKind) -> Fault {
        let deadline = Instant::now() + budget;
        let mut seen: Option<Fault> = None;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let frame = match self.frames.recv_timeout(left) {
                Ok(frame) => frame,
                Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => panic!(
                    "waiting for a {:?} fault, the helper said {:?}{}",
                    kind,
                    self.seen,
                    match &seen {
                        Some(fault) => format!("; the only fault was {:?}", fault.kind),
                        None => " and no fault at all".to_owned(),
                    }
                ),
            };
            let Ok(message) = serde_json::from_slice::<FromHelper>(&frame.payload) else {
                continue;
            };
            match message {
                FromHelper::Fault { fault, .. } if fault.kind == kind => {
                    assert!(!fault.reason.is_empty(), "a fault names what happened");
                    return fault;
                }
                FromHelper::Fault { fault, .. } => {
                    seen.get_or_insert(fault);
                }
                other => self.seen.push(other),
            }
        }
    }

    /// Waits for the helper to close its end of the pipe.
    fn wait_for_close(&mut self, budget: Duration) {
        let deadline = Instant::now() + budget;
        loop {
            match self
                .frames
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(frame) => {
                    if let Ok(message) = serde_json::from_slice::<FromHelper>(&frame.payload) {
                        self.seen.push(message);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    panic!("the helper's pipe stayed open; it had said {:?}", self.seen)
                }
            }
        }
    }

    /// Waits for the child to exit, and reaps it.
    fn reap(&mut self, budget: Duration) -> ExitStatus {
        let deadline = Instant::now() + budget;
        loop {
            match self
                .child
                .try_wait()
                .expect("the helper is this test's child")
            {
                Some(status) => return status,
                None if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
                None => panic!("the helper is still running after its pipe closed"),
            }
        }
    }
}

impl Drop for Helper {
    /// Kills a helper a failed test left behind, and takes the cache with it.
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.cache);
    }
}

/// The Split sample, through the real helper: it marks a channel's row as it
/// starts, a row click its manifest takes becomes `ui.open_beside` with the
/// clicked room, and its row button becomes `voice.join` with the row's room.
/// So the helper forwards round 14's calls and hands a guest `row_click`.
#[test]
fn the_split_sample_marks_a_row_and_answers_its_clicks() {
    let mut helper = Helper::start("split");
    let split = plugin("split");
    let module = fixtures().join("split").join("plugin.js");
    helper.activate_module(&split, &module, PAGES);
    let FromHelper::Call { request, .. } = helper.wait_for(BUDGET, "ui.mark_row", |message| {
        matches!(message, FromHelper::Call { .. })
    }) else {
        unreachable!("waited for a call");
    };
    assert_eq!(request.method, "ui.mark_row");
    assert_eq!(request.payload["room"], "discord:1:2");
    assert_eq!(request.payload["buttons"][0]["id"], "join");

    let mut ask = |input: yapfast_plugin_api::message::InputEvent| {
        let id = helper.next_id();
        helper.send(
            FrameKind::Request,
            id,
            &ToHelper::Input {
                plugin: split.clone(),
                input,
            },
        );
        let FromHelper::Call { request, .. } = helper.wait_for(BUDGET, "a call", |message| {
            matches!(message, FromHelper::Call { .. })
        }) else {
            unreachable!("waited for a call");
        };
        request
    };
    let beside = ask(yapfast_plugin_api::message::InputEvent::RowClick {
        room: "discord:@me:7".into(),
        click: "ctrl".into(),
    });
    assert_eq!(beside.method, "ui.open_beside");
    assert_eq!(beside.payload["room"], "discord:@me:7");
    let join = ask(yapfast_plugin_api::message::InputEvent::Widget {
        slot: "channel.rows".into(),
        id: "join".into(),
        value: String::new(),
        subject: "discord:1:9".into(),
    });
    assert_eq!(join.method, "voice.join");
    assert_eq!(join.payload["room"], "discord:1:9");
}

#[test]
fn each_runtime_has_private_globals_and_only_explicit_rpc_exports() {
    let mut helper = Helper::start("isolation");
    let script = helper.cache.join("private.js");
    std::fs::write(
        &script,
        r#"
        if (globalThis.owner) throw Error("shared global");
        globalThis.owner = true;
        let state;
        yapfast.register({
            activate(input) { state = input.state ?? "fresh"; },
            deactivate() { return { state: state + "!" }; },
            exports: { echo(bytes) { return bytes; } }
        });
    "#,
    )
    .unwrap();
    let a = plugin("first");
    let b = plugin("second");
    for id in [&a, &b] {
        helper.activate_module(id, &script, PAGES);
        helper.wait_for(BUDGET, "activation", |msg| {
            matches!(msg, FromHelper::Activated { .. })
        });
    }
    for (name, allowed) in [("echo", true), ("yf_event", false), ("constructor", false)] {
        let id = helper.next_id();
        helper.send(
            FrameKind::Request,
            id,
            &ToHelper::Invoke {
                plugin: a.clone(),
                function: name.into(),
                args_base64: "AP8=".into(),
            },
        );
        let FromHelper::Invoked {
            answer_base64,
            fault,
        } = helper.wait_for(BUDGET, name, |msg| {
            matches!(msg, FromHelper::Invoked { .. })
        })
        else {
            unreachable!()
        };
        assert_eq!(fault.is_none(), allowed, "{fault:?}");
        assert_eq!(answer_base64.as_deref(), allowed.then_some("AP8="));
    }
    for expected in ["fresh!", "fresh!!"] {
        let id = helper.next_id();
        helper.send(
            FrameKind::Request,
            id,
            &ToHelper::Deactivate { plugin: b.clone() },
        );
        let FromHelper::Deactivated { state, .. } = helper.wait_for(BUDGET, "deactivate", |msg| {
            matches!(msg, FromHelper::Deactivated { .. })
        }) else {
            unreachable!()
        };
        assert_eq!(state.as_deref(), Some(expected));
        helper.activate_loaded(&b);
        let FromHelper::Activated { state, .. } = helper.wait_for(BUDGET, "reactivate", |msg| {
            matches!(msg, FromHelper::Activated { .. })
        }) else {
            unreachable!()
        };
        assert_eq!(state.as_deref(), Some(expected));
    }
}

#[test]
fn initialization_and_recursive_calls_are_bounded() {
    for (name, source, kind) in [
        ("top-spin", "for (;;) {}", FaultKind::Deadline),
        ("recursion", "function f(){f()} f()", FaultKind::Trap),
        (
            "bad-init",
            "yapfast.register({invalid(){}})",
            FaultKind::Trap,
        ),
        ("missing", "void 0", FaultKind::Trap),
        (
            "promise",
            "yapfast.register({async activate(){}})",
            FaultKind::Trap,
        ),
        ("malformed", "yapfast.register({", FaultKind::BadModule),
    ] {
        let mut helper = Helper::start_with_slack(name, 1);
        let script = helper.cache.join("bad.js");
        std::fs::write(&script, source).unwrap();
        helper.activate_module(&plugin(name), &script, PAGES);
        helper.wait_for_fault(BUDGET, kind);
    }
}

#[test]
fn the_bundled_examples_activate_under_their_declared_limits() {
    let fixtures = fixtures();
    let examples = repository().join("plugins");
    for directory in [fixtures, examples] {
        for entry in std::fs::read_dir(directory).unwrap() {
            let folder = entry.unwrap().path();
            let path = folder.join("yapfast-plugin.json");
            if !path.is_file() {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            // The window also owns preview-only data fixtures here.
            if serde_json::from_str::<serde_json::Value>(&text)
                .unwrap()
                .get("script")
                .is_none()
            {
                continue;
            }
            let manifest = yapfast_plugin_api::manifest::PluginManifest::parse(&text)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            let Some(script) = manifest.script else {
                continue;
            };
            let mut helper = Helper::start("bundled-examples");
            let request = helper.activate_module(
                &manifest.id,
                &folder.join(script),
                manifest.limits.memory_pages,
            );
            let (reply, _) = helper.wait_for_frame(BUDGET, manifest.id.as_str(), |message| {
                matches!(message, FromHelper::Activated { plugin, memory_pages, .. }
                    if plugin == &manifest.id && *memory_pages == manifest.limits.memory_pages)
            });
            assert_eq!(
                reply, request,
                "the activation reply clears its own deadline"
            );
        }
    }
}

fn script_digest(path: &std::path::Path) -> String {
    use sha2::{Digest, Sha256};
    yapfast_plugin_host::hex(&Sha256::digest(std::fs::read(path).unwrap()))
}

#[test]
fn a_script_replaced_after_verification_is_refused_before_compilation() {
    let mut helper = Helper::start("digest");
    let script = helper.cache.join("changed.js");
    std::fs::write(&script, "yapfast.register({})").unwrap();
    let script_sha256 = script_digest(&script);
    std::fs::write(&script, "not valid source!").unwrap();
    let id = helper.next_id();
    helper.send(
        FrameKind::Request,
        id,
        &ToHelper::Activate {
            plugin: plugin("changed"),
            load: Some(Activation {
                script,
                script_sha256,
                memory_pages: PAGES,
                state: None,
                hooks: false,
            }),
        },
    );
    let fault = helper.wait_for_fault(BUDGET, FaultKind::BadModule);
    assert!(fault.reason.contains("verified package"), "{fault:?}");
}

#[test]
fn a_trapped_rpc_cannot_leak_partially_mutated_state() {
    let mut helper = Helper::start("rpc-trap");
    let script = helper.cache.join("rpc.js");
    std::fs::write(
        &script,
        r#"
        let dirty = false;
        yapfast.register({ exports: {
            fail() { dirty = true; throw Error("failed"); },
            state() { return dirty ? "AQ==" : "AA=="; }
        }});
    "#,
    )
    .unwrap();
    let plugin = plugin("rpc");
    helper.activate_module(&plugin, &script, PAGES);
    helper.wait_for(BUDGET, "activation", |msg| {
        matches!(msg, FromHelper::Activated { .. })
    });
    for function in ["fail", "state"] {
        let id = helper.next_id();
        helper.send(
            FrameKind::Request,
            id,
            &ToHelper::Invoke {
                plugin: plugin.clone(),
                function: function.into(),
                args_base64: String::new(),
            },
        );
        let result = helper.wait_for(BUDGET, "RPC", |msg| {
            matches!(msg, FromHelper::Invoked { .. })
        });
        let FromHelper::Invoked {
            answer_base64,
            fault,
        } = result
        else {
            unreachable!()
        };
        if function == "fail" {
            assert_eq!(fault.unwrap().kind, FaultKind::Trap);
            helper.wait_for_fault(BUDGET, FaultKind::Trap);
            helper.activate_loaded(&plugin);
            helper.wait_for(BUDGET, "reactivation", |msg| {
                matches!(msg, FromHelper::Activated { .. })
            });
        } else {
            assert_eq!(answer_base64.as_deref(), Some("AA=="), "{fault:?}");
        }
    }
}

#[test]
fn fired_timers_no_longer_pin_instances_under_memory_pressure() {
    let mut helper = Helper::start("timer-budget");
    helper.send(
        FrameKind::Request,
        0,
        &ToHelper::Limits {
            memory_mib: 128,
            idle_minutes: 5,
        },
    );
    let script = helper.cache.join("once.js");
    std::fs::write(
        &script,
        r#"
        yapfast.register({
            activate() { yapfast.post("timers.after", {tag:"once", interval_ms:100}); },
            event(batch) {
                if (batch.timers?.includes("once")) yapfast.post("log", {message:"fired"});
            }
        });
    "#,
    )
    .unwrap();
    // Two instances fill the worker budget. The third needs a spent timer's slot.
    for name in ["one", "two", "three"] {
        let id = plugin(name);
        helper.activate_module(&id, &script, 1024);
        helper.wait_for(BUDGET, "activation", |msg| {
            matches!(msg, FromHelper::Activated { .. })
        });
        helper.send(
            FrameKind::Request,
            0,
            &ToHelper::Kick {
                plugin: id.clone(),
                timer: Some("once".into()),
            },
        );
        helper.wait_for(
            BUDGET,
            "tick",
            |msg| matches!(msg, FromHelper::Log { plugin, .. } if plugin == &id),
        );
        helper.event(&id, an_event());
        helper.wait_for(BUDGET, "idle", |msg| {
            matches!(msg, FromHelper::EventDone { .. })
        });
    }
}
