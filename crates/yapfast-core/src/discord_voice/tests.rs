use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn a_failed_join_shows_the_step_that_failed() {
    let failed =
        anyhow::anyhow!("the voice server didn't answer address discovery, asked 5 times over 5 s");
    assert_eq!(
        join_failed("1", Step::Connecting, failed).to_string(),
        "Couldn't connect to Discord voice: the voice server didn't answer address discovery, \
         asked 5 times over 5 s."
    );
    // The gateway's errors are sentences of their own.
    let failed = anyhow::anyhow!("Discord disconnected while joining voice.");
    assert_eq!(
        join_failed(PRIVATE, Step::Asking, failed).to_string(),
        "Discord disconnected while joining voice."
    );
}

/// This account's own stream shows as LIVE in the call once its worker
/// reports it, whether or not Discord's voice state says so yet.
#[test]
fn the_own_stream_is_live_in_the_call_once_it_is() {
    let member = |user: &str| yapfast_discord::service::VoiceMember {
        user_id: user.into(),
        name: user.into(),
        avatar: String::new(),
        muted: false,
        deafened: false,
        self_muted: false,
        self_deafened: false,
        server_muted: false,
        speaking_blocked: false,
        server_deafened: false,
        streaming: false,
        video: false,
        elsewhere: false,
        joined: None,
        style: None,
        tag: None,
    };
    let mut snapshot = yapfast_discord::service::Snapshot::default();
    snapshot
        .voice
        .insert("5".into(), vec![member("me"), member("you")]);
    let mut state = State::default();
    let cameras = Cameras::start(None);
    let streaming = |state: &State| -> Vec<bool> {
        discord_participants(&snapshot, "5", "me", state, &[], false, None, &cameras)
            .iter()
            .map(|person| person.streaming)
            .collect()
    };
    assert_eq!(streaming(&state), [false, false]);
    let frames = Arc::new(crate::frames::Frames::create(2, 2).unwrap());
    state.sharing = Some(Sharing {
        phase: SharePhase::Starting,
        gpu_encoding_fallback: false,
        resolution: Default::default(),
        source_size: None,
        source_title: None,
        frames,
        viewers: vec![],
    });
    assert_eq!(streaming(&state), [false, false], "not until it's live");
    if let Some(sharing) = state.sharing.as_mut() {
        sharing.phase = SharePhase::Live;
    }
    assert_eq!(
        streaming(&state),
        [true, false],
        "this account, and no other"
    );
}

/// Held by each test that joins a call in the fake Discord, so one runs at
/// a time: they join as the same account, which sees another's join as
/// joining elsewhere and ends its call, and the fake's voice controls are
/// for every call.
static CALLS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Posts to one of the fake Discord's controls.
async fn control(path: &str) -> String {
    ask("POST", path).await
}

/// Asks one of the fake Discord's controls, for its answer, head and all.
async fn ask(method: &str, path: &str) -> String {
    let server = yapfast_discord::client::test_server().unwrap();
    let address = server.trim_start_matches("http://").trim_end_matches('/');
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    stream
        .write_all(
            format!(
                "{method} {path} HTTP/1.1\r\nHost: {address}\r\n\
                 Content-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/fake_discord.ts and YAPFAST_DISCORD_TEST_SERVER"]
async fn a_call_that_cant_connect_says_why() {
    assert!(
        yapfast_discord::client::test_server().is_some(),
        "set YAPFAST_DISCORD_TEST_SERVER to the fake Discord"
    );
    let _alone = CALLS.lock().await;
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let discord = Discord::start(yapfast_discord::token::load().unwrap()).unwrap();
    let mut online = discord.snapshots();
    tokio::time::timeout(
        Duration::from_secs(10),
        online.wait_for(|snapshot| snapshot.status == Status::Online),
    )
    .await
    .expect("the fake Discord answers")
    .unwrap();
    assert!(
        control("/_control/voice-discovery?off")
            .await
            .contains("ignored")
    );
    let (_commands, mut received) = mpsc::unbounded_channel();
    let (snapshots, _states) = watch::channel(State::default());
    let mut state = State::default();
    let result = tokio::time::timeout(
        Duration::from_secs(20),
        call(
            &discord,
            "1400000000000000100",
            "1400000000000000103",
            &mut state,
            &mut received,
            &snapshots,
            None,
        ),
    )
    .await;
    control("/_control/voice-discovery").await;
    // What the voice worker puts in the state the UI shows.
    let error = result.expect("the call gave up").unwrap_err().to_string();
    assert!(
        error.starts_with(
            "Couldn't connect to Discord voice: the voice server didn't answer address discovery"
        ),
        "{error}"
    );
}

/// Discord's client keeps the user's own mute apart from deafening:
/// undeafening gives the microphone back to one who wasn't muted, leaves
/// one who was, and a call joined deafened and unmuted starts talking once
/// it hears.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/fake_discord.ts and YAPFAST_DISCORD_TEST_SERVER"]
async fn undeafening_leaves_the_mute_as_it_was() {
    assert!(
        yapfast_discord::client::test_server().is_some(),
        "set YAPFAST_DISCORD_TEST_SERVER to the fake Discord"
    );
    let _alone = CALLS.lock().await;
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let discord = Discord::start(yapfast_discord::token::load().unwrap()).unwrap();
    let mut online = discord.snapshots();
    tokio::time::timeout(
        Duration::from_secs(10),
        online.wait_for(|snapshot| snapshot.status == Status::Online),
    )
    .await
    .expect("the fake Discord answers")
    .unwrap();
    let (commands, mut received) = mpsc::unbounded_channel();
    let (snapshots, mut states) = watch::channel(State::default());
    let mut state = State::default();
    let call = call(
        &discord,
        "1400000000000000100",
        "1400000000000000103",
        &mut state,
        &mut received,
        &snapshots,
        None,
    );
    let steps = async {
        tokio::time::timeout(
            Duration::from_secs(20),
            states.wait_for(|state| state.phase == Phase::Connected),
        )
        .await
        .expect("the call connects")
        .unwrap();
        // Each step's command, and the call after it: muted, deafened.
        // Every one differs from the one before, so none passes unanswered.
        for (step, (command, after)) in [
            (Command::Mute(false), (false, false)),
            (Command::Deafen(true), (true, true)),
            (Command::Deafen(false), (false, false)),
            (Command::Mute(true), (true, false)),
            (Command::Deafen(true), (true, true)),
            (Command::Deafen(false), (true, false)),
            (Command::DeafenUnmuted, (true, true)),
            (Command::Deafen(false), (false, false)),
            // Unmuting while deafened undeafens.
            (Command::Deafen(true), (true, true)),
            (Command::Mute(false), (false, false)),
        ]
        .into_iter()
        .enumerate()
        {
            commands.send(command).unwrap();
            let reached = tokio::time::timeout(
                Duration::from_secs(5),
                states.wait_for(|state| (state.muted, state.deafened) == after),
            )
            .await
            .is_ok();
            let now = states.borrow().clone();
            assert!(
                reached,
                "step {step}: muted {}, deafened {}, error {:?}",
                now.muted, now.deafened, now.error
            );
        }
        commands.send(Command::Leave).unwrap();
    };
    tokio::pin!(call);
    tokio::select! {
        ended = &mut call => panic!("the call ended: {ended:?}"),
        () = steps => {}
    }
    call.await.unwrap();
}

#[test]
fn a_resume_keeps_the_assignment_but_a_new_ready_invalidates_it() {
    let mut snapshot = Snapshot {
        status: Status::Online,
        gateway_epoch: 1,
        ..Default::default()
    };
    assert!(!gateway_lost(&snapshot, 1));
    snapshot.gateway_epoch = 2;
    assert!(gateway_lost(&snapshot, 1));
    assert!(!gateway_lost(&snapshot, 2));
    snapshot.status = Status::Offline(String::new());
    assert!(gateway_lost(&snapshot, 2));
}

#[test]
fn a_mute_while_reconnecting_holds_once_the_call_is_back() {
    let mut state = State {
        phase: Phase::Connected,
        room: Some("discord:10:11".into()),
        muted: false,
        ..State::default()
    };
    reconnecting(&mut state);
    assert_eq!(state.phase, Phase::Reconnecting);
    assert_eq!(state.room.as_deref(), Some("discord:10:11"));
    for (command, after) in [
        (Command::Mute(true), (true, false)),
        (Command::Mute(false), (false, false)),
        (Command::Deafen(true), (true, true)),
        (Command::Deafen(false), (false, false)),
        (Command::Mute(true), (true, false)),
        (Command::Deafen(true), (true, true)),
        (Command::Deafen(false), (true, false)),
        (Command::DeafenUnmuted, (true, true)),
        (Command::Mute(false), (false, false)),
    ] {
        mute_while_reconnecting(&mut state, &command);
        assert_eq!((state.muted, state.deafened), after);
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/fake_discord.ts and YAPFAST_DISCORD_TEST_SERVER"]
async fn a_fresh_assignment_recovers_once_then_allows_an_immediate_rejoin() -> Result<()> {
    assert!(yapfast_discord::client::test_server().is_some());
    let _alone = CALLS.lock().await;
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let discord = Discord::start(yapfast_discord::token::load()?)?;
    let mut online = discord.snapshots();
    tokio::time::timeout(
        Duration::from_secs(10),
        online.wait_for(|s| s.status == Status::Online),
    )
    .await??;
    let guild = "1400000000000000100";
    let channel = "1400000000000000103";
    enum Scenario {
        Expired,
        NewGateway,
        Cancel,
    }
    // Each scenario's command once connected, and what the call shows then
    // and after it reconnected: muted, deafened.
    for (scenario, command, kept) in [
        (Scenario::Expired, Command::Mute(false), (false, false)),
        (Scenario::NewGateway, Command::Deafen(true), (true, true)),
        (Scenario::Cancel, Command::Mute(true), (true, false)),
    ] {
        let fresh = matches!(scenario, Scenario::NewGateway);
        let cancel = matches!(scenario, Scenario::Cancel);
        let epoch = online.borrow().gateway_epoch;
        let (commands, mut received) = mpsc::unbounded_channel();
        let (snapshots, mut states) = watch::channel(State::default());
        let mut state = State::default();
        let active = call(
            &discord,
            guild,
            channel,
            &mut state,
            &mut received,
            &snapshots,
            None,
        );
        tokio::pin!(active);
        let steps = async {
            states.wait_for(|s| s.phase == Phase::Connected).await?;
            commands
                .send(command)
                .map_err(|_| anyhow::anyhow!("call stopped"))?;
            states.wait_for(|s| (s.muted, s.deafened) == kept).await?;
            if fresh {
                assert!(
                    control("/_control/gateway-reconnect?fresh")
                        .await
                        .contains("asked gateways")
                );
            } else {
                assert!(
                    control("/_control/voice-drop?code=4006")
                        .await
                        .contains("dropped 1")
                );
            }
            let waiting = states
                .wait_for(|s| s.phase != Phase::Connected)
                .await?
                .clone();
            assert_eq!(waiting.phase, Phase::Reconnecting, "never leaves");
            assert_eq!((waiting.muted, waiting.deafened), kept);
            if cancel {
                return anyhow::Ok(());
            }
            let back = states
                .wait_for(|s| s.phase == Phase::Connected)
                .await?
                .clone();
            assert_eq!((back.muted, back.deafened), kept, "kept through it");
            assert_eq!(online.borrow().gateway_epoch != epoch, fresh);
            anyhow::Ok(())
        };
        tokio::select! {
            biased;
            result = tokio::time::timeout(Duration::from_secs(50), steps) => result??,
            ended = &mut active => bail!("call ended before recovery (fresh={fresh}, phase={:?}): {ended:?}", states.borrow().phase),
        }
        if fresh || cancel {
            commands
                .send(Command::Leave)
                .map_err(|_| anyhow::anyhow!("call stopped"))?;
        } else {
            assert!(
                control("/_control/voice-drop?code=4006")
                    .await
                    .contains("dropped 1")
            );
        }
        let result = tokio::time::timeout(Duration::from_secs(8), active).await?;
        if fresh || cancel {
            result?;
            if cancel {
                assert_eq!(
                    states.borrow().phase,
                    Phase::Reconnecting,
                    "left before reconnecting"
                );
            }
        } else {
            assert!(result.is_err_and(|error| matches!(
                error.downcast_ref::<VoiceEnd>(),
                Some(VoiceEnd::Expired)
            )));
        }
        join_then_leave(&discord, guild, channel, "immediate rejoin").await;
    }
    Ok(())
}

/// Moved to another channel, the call shows it together with the people there:
/// the last channel's, still listed for a moment, would sound like leaving.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/fake_discord.ts and YAPFAST_DISCORD_TEST_SERVER"]
async fn a_voice_call_moved_shows_the_people_there_at_once() {
    assert!(
        yapfast_discord::client::test_server().is_some(),
        "set YAPFAST_DISCORD_TEST_SERVER to the fake Discord"
    );
    let _alone = CALLS.lock().await;
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let discord = Discord::start(yapfast_discord::token::load().unwrap()).unwrap();
    let mut online = discord.snapshots();
    tokio::time::timeout(
        Duration::from_secs(10),
        online.wait_for(|snapshot| snapshot.status == Status::Online),
    )
    .await
    .expect("the fake Discord answers")
    .unwrap();
    const GUILD: &str = "1400000000000000100";
    const CREATE_ROOM: &str = "1400000000000000104";
    let (commands, mut received) = mpsc::unbounded_channel();
    let (snapshots, mut states) = watch::channel(State::default());
    let mut state = State::default();
    let call = call(
        &discord,
        GUILD,
        "1400000000000000103",
        &mut state,
        &mut received,
        &snapshots,
        None,
    );
    let others = |state: &State| state.participants.iter().any(|person| !person.local);
    let steps = async {
        tokio::time::timeout(
            Duration::from_secs(20),
            states.wait_for(|state| state.phase == Phase::Connected && others(state)),
        )
        .await
        .expect("the call connects with people in it")
        .unwrap();
        control(&format!("/_control/voice-move?channel={CREATE_ROOM}")).await;
        let room = crate::discord::room_id(GUILD, CREATE_ROOM);
        let moved = tokio::time::timeout(
            Duration::from_secs(10),
            states.wait_for(|state| state.room.as_ref() == Some(&room)),
        )
        .await
        .expect("the call shows the channel it moved to")
        .unwrap()
        .clone();
        assert!(!others(&moved), "{:?}", moved.participants);
        commands.send(Command::Leave).unwrap();
    };
    tokio::pin!(call);
    tokio::select! {
        ended = &mut call => panic!("the call ended: {ended:?}"),
        () = steps => {}
    }
    call.await.unwrap();
}

/// One call in `guild`'s `channel` until it connects, then left; the next
/// call starts straight after, as switching calls leaves one and joins the
/// next.
async fn join_then_leave(discord: &Discord, guild: &str, channel: &str, what: &str) {
    let (commands, mut received) = mpsc::unbounded_channel();
    let (snapshots, mut states) = watch::channel(State::default());
    let mut state = State::default();
    let call = call(
        discord,
        guild,
        channel,
        &mut state,
        &mut received,
        &snapshots,
        None,
    );
    let steps = async {
        let reached = tokio::time::timeout(
            Duration::from_secs(20),
            states.wait_for(|state| state.phase == Phase::Connected),
        )
        .await
        .is_ok();
        let now = states.borrow().clone();
        assert!(reached, "{what}: the call didn't connect: {:?}", now.error);
        commands.send(Command::Leave).unwrap();
    };
    tokio::pin!(call);
    tokio::select! {
        ended = &mut call => panic!("{what}: the call ended: {ended:?}"),
        () = steps => {}
    }
    call.await.unwrap();
}

/// Switching calls: from a server's voice channel to another of its
/// channels, to a DM's call, back, and again after the gateway resumes; each
/// next call connects.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/fake_discord.ts and YAPFAST_DISCORD_TEST_SERVER"]
async fn switching_calls_joins_each_next_one() {
    assert!(
        yapfast_discord::client::test_server().is_some(),
        "set YAPFAST_DISCORD_TEST_SERVER to the fake Discord"
    );
    let _alone = CALLS.lock().await;
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let discord = Discord::start(yapfast_discord::token::load().unwrap()).unwrap();
    let mut online = discord.snapshots();
    tokio::time::timeout(
        Duration::from_secs(10),
        online.wait_for(|snapshot| snapshot.status == Status::Online),
    )
    .await
    .expect("the fake Discord answers")
    .unwrap();
    const GUILD: &str = "1400000000000000100";
    const LOUNGE: &str = "1400000000000000103";
    const ALICES_ROOM: &str = "1400000000000000105";
    const DM_BOB: &str = "1400000000000000120";
    join_then_leave(&discord, GUILD, LOUNGE, "the Lounge").await;
    join_then_leave(
        &discord,
        GUILD,
        ALICES_ROOM,
        "another channel of the server",
    )
    .await;
    join_then_leave(&discord, PRIVATE, DM_BOB, "Bob's DM call").await;
    join_then_leave(&discord, GUILD, LOUNGE, "back to the Lounge").await;
    // Discord asks the gateway to reconnect (op 7): it resumes its session
    // (op 6), and the next joins go through the resumed connection.
    // How often the fake saw clients identify and resume.
    let sessions = || async {
        let answer = control("/_control/sessions").await;
        let body = answer.split("\r\n\r\n").nth(1).unwrap_or_default();
        let counts = serde_json::from_str::<serde_json::Value>(body).unwrap();
        (
            counts["identifies"].as_u64().unwrap(),
            counts["resumes"].as_u64().unwrap(),
        )
    };
    let (identifies_before, resumes_before) = sessions().await;
    assert!(
        control("/_control/gateway-reconnect")
            .await
            .contains("reconnect")
    );
    // The client resumes at once; a try that fails waits 2–3 s, then 4–5 s,
    // before the next, so a resume that needs retries goes past a few
    // seconds. The test waits for the resume itself, up to a deadline that
    // holds the client's whole schedule, and stops as soon as this client's
    // session ends instead of resuming.
    let resumed = async {
        while sessions().await.1 == resumes_before {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let ended = online.wait_for(|snapshot| snapshot.status != Status::Online);
    let outcome = tokio::time::timeout(Duration::from_secs(120), async {
        tokio::select! {
            () = resumed => None,
            ended = ended => Some(ended.map(|snapshot| snapshot.status.clone())),
        }
    })
    .await;
    let failure = match outcome {
        Ok(None) => None,
        Ok(Some(Ok(status))) => Some(format!("the session ended instead: {status:?}")),
        Ok(Some(Err(_))) => Some("the client stopped".to_owned()),
        Err(_) => Some("no resume within 120 s".to_owned()),
    };
    let (identifies, resumes) = sessions().await;
    assert!(
        failure.is_none(),
        "the gateway resumed: {}; the fake's resumes went {resumes_before} -> {resumes}, \
         identifies {identifies_before} -> {identifies}",
        failure.unwrap_or_default()
    );
    join_then_leave(&discord, GUILD, LOUNGE, "the Lounge after a resume").await;
    join_then_leave(&discord, PRIVATE, DM_BOB, "Bob's DM call after a resume").await;
}

/// The wait before leaving a call left alone, shorter in a test that sets
/// it; see [`idle_wait`].
pub(super) static IDLE_WAIT: std::sync::Mutex<Option<Duration>> = std::sync::Mutex::new(None);

/// How a call Bob starts and then leaves went: how long after he hung up
/// it ended by itself, or `None` when it was still going after a few
/// waits, and was left then.
async fn after_bob_hangs_up(
    discord: &Discord,
    channel: &str,
    group: bool,
    wait: Duration,
) -> Option<Duration> {
    let me = discord.snapshots().borrow().user_id.clone().unwrap();
    let bob_there = |snapshot: &Arc<Snapshot>| {
        snapshot
            .voice
            .get(channel)
            .is_some_and(|members| members.iter().any(|member| member.user_id != me))
    };
    let mut snapshots_seen = discord.snapshots();
    let calling = control(if group {
        "/_control/call?group"
    } else {
        "/_control/call"
    })
    .await;
    assert!(calling.contains("Bob is calling"), "{calling}");
    tokio::time::timeout(Duration::from_secs(10), snapshots_seen.wait_for(bob_there))
        .await
        .expect("Bob is in the call")
        .unwrap();
    let (commands, mut received) = mpsc::unbounded_channel();
    let (snapshots, mut states) = watch::channel(State::default());
    let mut state = State::default();
    let call = call(
        discord,
        PRIVATE,
        channel,
        &mut state,
        &mut received,
        &snapshots,
        None,
    );
    tokio::pin!(call);
    let connected = async {
        tokio::time::timeout(
            Duration::from_secs(20),
            states.wait_for(|state| state.phase == Phase::Connected),
        )
        .await
        .expect("the call connects")
        .unwrap();
        // Someone else there, the call stays past the wait.
        tokio::time::sleep(wait + Duration::from_secs(1)).await;
    };
    tokio::select! {
        ended = &mut call => panic!("the call ended with Bob in it: {ended:?}"),
        () = connected => {}
    }
    assert!(control("/_control/hang-up").await.contains("hung up"));
    let hung_up = std::time::Instant::now();
    let ended = tokio::select! {
        ended = &mut call => Some(ended),
        () = tokio::time::sleep(wait * 3) => None,
    };
    match ended {
        Some(ended) => {
            ended.unwrap();
            Some(hung_up.elapsed())
        }
        None => {
            commands.send(Command::Leave).unwrap();
            call.await.unwrap();
            None
        }
    }
}

/// As Discord's client does, a DM call everyone else has left ends after a
/// wait, with Clyde's note in the DM saying why; a group DM's call of more
/// people stays.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/fake_discord.ts and YAPFAST_DISCORD_TEST_SERVER"]
async fn a_dm_call_left_alone_ends_with_a_note() {
    assert!(
        yapfast_discord::client::test_server().is_some(),
        "set YAPFAST_DISCORD_TEST_SERVER to the fake Discord"
    );
    let _alone = CALLS.lock().await;
    /// Puts the wait back for the tests after, however this one ends.
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            *IDLE_WAIT
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
        }
    }
    let _reset = Reset;
    const WAIT: Duration = Duration::from_secs(2);
    *IDLE_WAIT.lock().unwrap() = Some(WAIT);
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let discord = Discord::start(yapfast_discord::token::load().unwrap()).unwrap();
    let mut online = discord.snapshots();
    tokio::time::timeout(
        Duration::from_secs(10),
        online.wait_for(|snapshot| snapshot.status == Status::Online),
    )
    .await
    .expect("the fake Discord answers")
    .unwrap();
    const DM_BOB: &str = "1400000000000000120";
    const WEEKEND: &str = "1400000000000000121";
    let mut live = discord.live();

    let ended = after_bob_hangs_up(&discord, DM_BOB, false, WAIT).await;
    let ended = ended.expect("the DM call ended by itself");
    assert!(ended >= WAIT, "not before the wait: {ended:?}");
    let note = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match live.recv().await {
                Ok(Live::Created(message))
                    if message.channel_id == DM_BOB && message.author_id == "1" =>
                {
                    break message;
                }
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(error) => panic!("{error}"),
            }
        }
    })
    .await
    .expect("Clyde's note in the DM");
    assert_eq!(note.content, IDLE_NOTE);
    assert!(note.ephemeral, "only this account sees it");
    assert_eq!((note.author.as_str(), note.bot), ("Clyde", true));

    // Weekend plans has Carol too, whom the call still rings.
    let ended = after_bob_hangs_up(&discord, WEEKEND, true, WAIT).await;
    assert_eq!(ended, None, "a group's call stays");
}

/// How many packets with sound in them the fake got from this account.
async fn voiced() -> u64 {
    let answer = ask("GET", "/_control/voice-audio").await;
    let json = &answer[answer.find("\r\n\r\n").unwrap()..];
    let json = &json[json.find('{').unwrap()..=json.rfind('}').unwrap()];
    let calls: serde_json::Value = serde_json::from_str(json).unwrap();
    let calls = calls.as_object().unwrap().values();
    calls.map(|call| call["voiced"].as_u64().unwrap()).sum()
}

/// How many microphones were opened so far, and how many are open.
fn microphones() -> (usize, usize) {
    use crate::audio_io::silent::microphones::{CLOSED, OPENED};
    use std::sync::atomic::Ordering::Relaxed;
    let closed = CLOSED.load(Relaxed);
    let opened = OPENED.load(Relaxed);
    (opened, opened - closed)
}

/// Checks that no microphone is open, that none opens and that nothing is
/// sent for over a second, some beeps long, once one closing has closed and
/// what was already on its way has come.
async fn closed(opened: usize, when: &str) {
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before = voiced().await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let sent = voiced().await - before;
    assert_eq!(
        (microphones(), sent),
        ((opened, 0), 0),
        "((microphones opened so far, open now), packets with sound sent) {when}"
    );
}

/// Checks that one microphone is open and what it hears is sent.
async fn heard(when: &str) {
    let before = voiced().await;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if voiced().await > before + 10 {
            assert_eq!(microphones().1, 1, "microphones open {when}");
            return;
        }
    }
    panic!("the microphone sent nothing {when}");
}

/// Waits for the call to be as `check` wants.
async fn shows(states: &mut watch::Receiver<State>, what: &str, check: impl Fn(&State) -> bool) {
    let found =
        tokio::time::timeout(Duration::from_secs(10), states.wait_for(|now| check(now))).await;
    assert!(found.is_ok_and(|state| state.is_ok()), "not {what}");
}

/// The microphone is closed in a stage's audience, and open for a speaker who
/// isn't muted, as in any voice channel.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs testing/fake_discord.ts and YAPFAST_DISCORD_TEST_SERVER"]
async fn a_stages_audience_opens_no_microphone() {
    const GUILD: &str = "1400000000000000100";
    const LOUNGE: &str = "1400000000000000103";
    const STAGE: &str = "1400000000000000108";
    const SPEAKER: &str = "/_control/stage-person?as=speaker";
    const AUDIENCE: &str = "/_control/stage-person?as=audience";
    assert!(
        yapfast_discord::client::test_server().is_some(),
        "set YAPFAST_DISCORD_TEST_SERVER to the fake Discord"
    );
    let _alone = CALLS.lock().await;
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let discord = Discord::start(yapfast_discord::token::load().unwrap()).unwrap();
    let mut online = discord.snapshots();
    let wait = Duration::from_secs(10);
    tokio::time::timeout(
        wait,
        online.wait_for(|snapshot| snapshot.status == Status::Online),
    )
    .await
    .expect("the fake Discord answers")
    .unwrap();
    control("/_control/stage").await;
    tokio::time::timeout(
        wait,
        online.wait_for(|snapshot| {
            let mut channels = snapshot.servers.iter().flat_map(|s| &s.voice_channels);
            channels.any(|channel| channel.id == STAGE && channel.stage)
        }),
    )
    .await
    .expect("the stage channel shows")
    .unwrap();

    crate::audio_io::silent::microphones::BEEPS.store(true, std::sync::atomic::Ordering::Relaxed);
    let (commands, mut received) = mpsc::unbounded_channel();
    let (snapshots, mut states) = watch::channel(State::default());
    let mut state = State::default();
    let call = call(
        &discord,
        GUILD,
        STAGE,
        &mut state,
        &mut received,
        &snapshots,
        None,
    );
    let steps = async {
        let states = &mut states;
        let send = |command| commands.send(command).unwrap();
        let blocked = |state: &State| state.speaking_blocked();
        let speaker = |state: &State| {
            !state.speaking_blocked() && state.participants.iter().any(|person| person.local)
        };
        let muted = |state: &State| state.muted;
        let unmuted = |state: &State| !state.muted;
        let opened = microphones().0;

        // Unmuting, as the preference to join unmuted does, opens nothing in
        // the audience; becoming a speaker then does.
        shows(states, "in the audience", blocked).await;
        send(Command::Mute(false));
        shows(states, "unmuted", unmuted).await;
        closed(opened, "in the audience").await;
        // An invitation lifts suppression before the listener accepts.
        let invite = control("/_control/stage-person?as=invited").await;
        assert!(invite.contains("Alice is invited"), "{invite}");
        closed(opened, "while invited to speak").await;
        assert!(states.borrow().speaking_blocked());
        control(SPEAKER).await;
        shows(states, "a speaker", speaker).await;
        heard("as a speaker").await;

        // Back in the audience it closes, and undeafening doesn't open it.
        let opened = microphones().0;
        control(AUDIENCE).await;
        shows(states, "back in the audience", blocked).await;
        closed(opened, "back in the audience").await;
        send(Command::Deafen(true));
        shows(states, "deafened", |state| state.deafened).await;
        send(Command::Deafen(false));
        shows(states, "undeafened", |state| !state.deafened).await;
        closed(opened, "after undeafening in the audience").await;

        // A muted speaker's stays closed until they unmute.
        send(Command::Mute(true));
        shows(states, "muted", muted).await;
        control(SPEAKER).await;
        shows(states, "a speaker again", speaker).await;
        closed(opened, "as a muted speaker").await;
        send(Command::Mute(false));
        heard("after unmuting as a speaker").await;
        // Unmuted again, as an app may ask, it stays open.
        let opened = microphones();
        send(Command::Mute(false));
        send(Command::StreamAudio(crate::voice::StreamAudio::Off));
        shows(states, "past the second unmute", |state| {
            state.stream_audio == crate::voice::StreamAudio::Off
        })
        .await;
        assert!(!states.borrow().muted);
        assert_eq!(microphones(), opened);

        // A redundant unmute must not wait for the running capture to finish.
        // A subsequent mute must be processed before the microphone's open
        // timeout, and no more audio may reach the voice server afterward.
        let opened = microphones().0;
        for _ in 0..8 {
            send(Command::Mute(false));
        }
        send(Command::Mute(true));
        tokio::time::timeout(Duration::from_secs(2), states.wait_for(|state| state.muted))
            .await
            .expect("redundant unmute must not block the subsequent mute")
            .unwrap();
        closed(opened, "after redundant unmute requests").await;
        send(Command::Mute(false));
        heard("after unmuting again").await;

        // Moved from the audience to a voice channel it opens, and moved back
        // it closes. The fake has one voice server to move to, so nothing
        // could be sent after the second move, but the microphones count.
        let opened = microphones().0;
        control(AUDIENCE).await;
        shows(states, "in the audience, unmuted", blocked).await;
        closed(opened, "in the audience before moving").await;
        control(&format!("/_control/voice-move?channel={LOUNGE}")).await;
        shows(states, "in the Lounge", speaker).await;
        heard("in the Lounge").await;

        // Quickly toggling mute in a voice channel must leave the final
        // muted state silent, and a later unmute must restore audio.
        for _ in 0..8 {
            send(Command::Mute(true));
            send(Command::Mute(false));
        }
        send(Command::Mute(true));
        // Changing the speaker gives us a distinct acknowledgement after
        // the queued mute requests, without touching the microphone.
        send(Command::Speaker(Some("mute-race-test".into())));
        shows(states, "after toggling mute", |state| {
            state.muted && state.speaker.as_deref() == Some("mute-race-test")
        })
        .await;
        let opened = microphones().0;
        closed(opened, "after toggling mute in the Lounge").await;
        send(Command::Mute(false));
        heard("after toggling mute and unmuting again").await;

        let opened = microphones().0;
        control(&format!("/_control/voice-move?channel={STAGE}")).await;
        shows(states, "moved to the audience", blocked).await;
        closed(opened, "after moving to the audience").await;
        send(Command::Leave);
    };
    let (ended, ()) = tokio::join!(call, steps);
    ended.unwrap();
    crate::audio_io::silent::microphones::BEEPS.store(false, std::sync::atomic::Ordering::Relaxed);
}
