use super::*;

impl Drop for Session {
    fn drop(&mut self) {
        // A session that ends without a clean stop, such as one aborted while the
        // application exits, must not leave the process behind.
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

impl Session {
    /// Starts a helper and the threads that talk to it, with `memory_bytes`
    /// as the plugin budget the parent's walls enforce where they can.
    pub(super) fn start(
        data_dir: &Path,
        stderr: fn() -> spawn::Stderr,
        memory_bytes: u64,
    ) -> Result<Session> {
        let Helper {
            child,
            stdin,
            stdout,
            job,
        } = spawn::start(data_dir, stderr(), memory_bytes)?;
        let (frames, inbound) = tokio::sync::mpsc::unbounded_channel();
        let reader = std::thread::Builder::new()
            .name("yapfast-plugins-read".to_owned())
            .spawn(move || {
                // Buffered, so a frame is one read rather than its header and
                // its payload apart, and a burst of answers is a few.
                let mut stdout = std::io::BufReader::with_capacity(64 << 10, stdout);
                loop {
                    match frame::read_frame(&mut stdout) {
                        Ok(Some(frame)) => {
                            if frames.send(Inbound::Frame(frame)).is_err() {
                                return;
                            }
                        }
                        Ok(None) => {
                            let _ = frames.send(Inbound::Closed(None));
                            return;
                        }
                        Err(error) => {
                            let _ = frames.send(Inbound::Closed(Some(error.to_string())));
                            return;
                        }
                    }
                }
            })
            .context("could not start the thread reading the plugin helper")?;
        let (writer, writes) = std::sync::mpsc::channel::<Frame>();
        std::thread::Builder::new()
            .name("yapfast-plugins-write".to_owned())
            .spawn(move || {
                // One write per frame rather than its header and its payload
                // apart; `write_frame` flushes at the end of each.
                let mut stdin = std::io::BufWriter::with_capacity(64 << 10, stdin);
                for frame in writes {
                    if frame::write_frame(&mut stdin, &frame).is_err() {
                        return;
                    }
                }
            })
            .context("could not start the thread writing to the plugin helper")?;
        static NEXT_BASE: AtomicU64 = AtomicU64::new(0);
        let call_base = NEXT_BASE
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |base| {
                base.checked_add(Self::CALL_RANGE)
            })
            .map_err(|_| anyhow::anyhow!("exhausted helper session IDs"))?;
        Ok(Session {
            call_base,
            child,
            job,
            writer,
            inbound,
            reader: Some(reader),
            next_id: 0,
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
        })
    }

    /// Adds a command to the front of the queue, for one that arrived before the
    /// process did.
    pub(super) fn queue(&mut self, command: Request) {
        self.queued.push_back(command);
    }

    /// Lets every send this session was holding go out unchanged, or holds it
    /// back where a plugin in its chain says a message doesn't go without it.
    ///
    /// Called when the process ends, whatever the reason: a chain that can no
    /// longer answer must not keep the composer waiting for it.
    pub(super) fn fail_open(&mut self, shared: &Shared) {
        let pending = std::mem::take(&mut self.pending);
        for pending in pending.into_values() {
            match pending.purpose {
                Purpose::Hook(held) => {
                    let chain = held.chain.clone();
                    held.fail(shared, &chain, "the plugin helper stopped");
                }
                // The two that answer a guest are dropped with the process:
                // there is no instance left to be told.
                Purpose::Agent { .. } | Purpose::Invocation { .. } | Purpose::Swap { .. } => {}
            }
        }
    }

    /// Runs the conversation until the helper goes or the parent is done.
    pub(super) async fn run(
        &mut self,
        shared: &Arc<Shared>,
        commands: &mut tokio::sync::mpsc::UnboundedReceiver<Request>,
    ) -> Ending {
        // Nothing else is sent before the helper has said which protocol it
        // speaks: a mismatch would otherwise show up as a timeout per request.
        self.send_message(&ToHelper::Hello { api: API_VERSION }, FrameKind::Hello);
        match tokio::time::timeout(HELLO_TIMEOUT, self.await_ready()).await {
            Ok(Ok((sandboxed, report))) => {
                shared.set_sandboxed(sandboxed);
                shared.set_sandbox_report(report);
            }
            Ok(Err(reason)) => return Ending::Gone(reason),
            Err(_) => return Ending::Gone("it didn't answer the hello".to_owned()),
        }
        // What the person allows the helper, before any work reaches it: a
        // change made while this one was starting is already in the shared
        // pair, and a change that arrives after this frame is sent again by
        // its own command. Sent twice it is idempotent, so neither ordering
        // loses a choice.
        let limits = shared.limits();
        self.send_message(
            &ToHelper::Limits {
                memory_mib: limits.memory_mib,
                idle_minutes: limits.idle_minutes,
            },
            FrameKind::Request,
        );
        loop {
            while let Some(command) = self.queued.pop_front() {
                if let Some(ending) = self.on_command(shared, command).await {
                    return ending;
                }
            }
            // What woke this loop is worked out before anything is done about it:
            // the `select!` futures hold a borrow of this session, and handling a
            // frame or a command needs it mutably.
            let deadline = self.next_deadline(shared);
            let waking = tokio::select! {
                biased;
                incoming = self.inbound.recv() => Waking::Helper(incoming.map(Box::new)),
                command = commands.recv() => Waking::Application(command.map(Box::new)),
                () = sleep_until(deadline) => Waking::Clock,
            };
            match waking {
                Waking::Helper(Some(inbound)) => match *inbound {
                    Inbound::Frame(frame) => {
                        if let Some(ending) = self.on_frame(shared, frame) {
                            return ending;
                        }
                    }
                    Inbound::Closed(reason) => return self.ending(reason),
                },
                Waking::Helper(None) => return self.ending(None),
                Waking::Application(Some(command)) => {
                    if let Some(ending) = self.on_command(shared, *command).await {
                        return ending;
                    }
                }
                // The bridge is gone: stop talking and let the process go.
                Waking::Application(None) => return Ending::Asked,
                Waking::Clock => self.on_tick(shared),
            }
        }
    }

    /// Waits for the helper's `Ready`, which is the answer to the hello.
    /// It answers whether the helper's OS sandbox is complete, and what the
    /// helper said of it, written out by [`sandbox_lines`].
    pub(super) async fn await_ready(&mut self) -> Result<(bool, String), String> {
        if let Some(incoming) = self.inbound.recv().await {
            let frame = match incoming {
                Inbound::Frame(frame) => frame,
                Inbound::Closed(reason) => {
                    return Err(reason.unwrap_or_else(|| "it closed the pipe".to_owned()));
                }
            };
            // The contract doesn't pin which frame kind carries the greeting, so
            // any of the three is accepted as long as it is a `Ready`.
            match serde_json::from_slice::<FromHelper>(&frame.payload) {
                Ok(FromHelper::Ready {
                    api,
                    version,
                    sandbox,
                }) => {
                    if api != API_VERSION {
                        return Err(format!(
                            "the helper speaks plugin API {api}, and this Yapfast speaks {API_VERSION}"
                        ));
                    }
                    tracing::debug!(%version, applied = ?sandbox.applied, "the plugin helper is up");
                    for reason in &sandbox.missing {
                        tracing::warn!("plugin helper sandbox: {reason}");
                    }
                    let lines = sandbox_lines(&version, &sandbox);
                    tracing::info!("plugin helper sandbox report:\n{lines}");
                    return Ok((sandbox.complete(), lines));
                }
                Ok(_) => return Err("it said something before the hello".to_owned()),
                Err(_) => return Err("its hello wasn't a message this build knows".to_owned()),
            }
        }
        Err("it closed the pipe before the hello".to_owned())
    }

    /// What ended this session, once the pipe has closed.
    ///
    /// A helper that goes with nothing outstanding has run out of work, which is
    /// how it is meant to end; one that goes with a request or an instance still
    /// live crashed, and is worth replacing.
    pub(super) fn ending(&self, reason: Option<String>) -> Ending {
        if self.asked {
            return Ending::Asked;
        }
        if self.active.is_empty() && self.pending.is_empty() {
            return Ending::Idle;
        }
        match &self.bye {
            Some(bye) => Ending::Gone(bye.clone()),
            None => Ending::Gone(reason.unwrap_or_else(|| "it closed the pipe".to_owned())),
        }
    }

    /// The next moment this session has work to do, if it has any.
    pub(super) fn next_deadline(&self, shared: &Shared) -> Option<Instant> {
        let pending = self.pending.values().map(|pending| pending.deadline).min();
        let batch = self.batches.values().map(|batch| batch.due).min();
        let timer = self.timers.values().map(|timer| timer.due).min();
        let paint = self.painting.due;
        let save = shared.store().pending_save();
        let dev = self.dev.values().map(|watch| watch.due).min();
        [pending, batch, timer, paint, save, dev]
            .into_iter()
            .flatten()
            .min()
    }
}

/// What a helper's `Ready` said about its sandbox, one fact to a line, for the
/// page's Sandbox check: the part a tester copies and sends back.
fn sandbox_lines(version: &str, sandbox: &yapfast_plugin_api::message::Sandbox) -> String {
    let mut lines = vec![
        format!("plugin helper {version}, {}", std::env::consts::OS),
        if sandbox.complete() {
            "sandbox: complete".to_owned()
        } else {
            "sandbox: NOT complete".to_owned()
        },
    ];
    if let Some(started) = crate::spawn::start_summary() {
        lines.push(format!("started: {started}"));
    }
    if let Some(short) = windows_in_short(&sandbox.applied) {
        lines.push(format!("in short: {short}"));
    }
    if let Some(cache) = crate::spawn::cache_note() {
        lines.push(format!("cache: {cache}"));
    }
    if sandbox.applied.is_empty() {
        lines.push("applied: nothing".to_owned());
    } else {
        lines.push("applied:".to_owned());
        lines.extend(sandbox.applied.iter().map(|part| format!("  {part}")));
    }
    if !sandbox.missing.is_empty() {
        lines.push("missing:".to_owned());
        lines.extend(sandbox.missing.iter().map(|why| format!("  {why}")));
    }
    if let Some(why) = crate::spawn::container_failure() {
        lines.push(format!("the AppContainer could not be made: {why}"));
    }
    if let Some(note) = crate::spawn::selftest_note() {
        lines.push(format!("start-up self-test: {note}"));
    }
    lines.join("\n")
}

/// The Sandbox check's text for a helper's `Ready`, exactly as Settings >
/// Plugins > Advanced shows it (with this process's notes about the last
/// start): for a Windows test that starts the helper without a session.
pub fn sandbox_check_text(version: &str, sandbox: &yapfast_plugin_api::message::Sandbox) -> String {
    sandbox_lines(version, sandbox)
}

/// The four Windows walls as yes or no, read from what the helper reported
/// (the kernel's answer, not the parent's plan); `None` for a report with no
/// Windows parts, as Linux's.
fn windows_in_short(applied: &[String]) -> Option<String> {
    let has = |name: &str| applied.iter().any(|part| part == name);
    let windows = ["job", "appcontainer", "low integrity"]
        .iter()
        .any(|name| has(name))
        || applied.iter().any(|part| part.starts_with("token"));
    if !windows {
        return None;
    }
    let container = has("appcontainer");
    // An AppContainer's token is Low already; elsewhere the helper drops to
    // it, which the token read back after the steps shows too.
    let low = container
        || has("low integrity")
        || applied
            .iter()
            .any(|part| part.starts_with("token after: integrity 0x1000"));
    let privileges = applied
        .iter()
        .find(|part| part.starts_with("no privileges"))
        .map_or("no", |_| "yes");
    let yes = |on: bool| if on { "yes" } else { "no" };
    Some(format!(
        "AppContainer {}, job {}, Low integrity {}, privileges removed {}",
        yes(container),
        yes(has("job")),
        yes(low),
        privileges
    ))
}

#[cfg(test)]
mod sandbox_lines_tests {
    use super::sandbox_lines;
    use yapfast_plugin_api::message::Sandbox;

    #[test]
    fn a_complete_sandbox_lists_each_part_on_its_own_line() {
        let sandbox = Sandbox {
            applied: vec!["appcontainer".to_owned(), "job memory 768 MiB".to_owned()],
            missing: Vec::new(),
        };
        let text = sandbox_lines("0.1.0", &sandbox);
        assert!(text.contains("sandbox: complete"), "{text}");
        assert!(
            text.contains("\n  appcontainer\n  job memory 768 MiB"),
            "{text}"
        );
        assert!(!text.contains("missing"), "{text}");
    }

    #[test]
    fn a_missing_part_says_why_and_the_sandbox_is_not_complete() {
        let sandbox = Sandbox {
            applied: vec!["job".to_owned()],
            missing: vec!["it runs outside an AppContainer".to_owned()],
        };
        let text = sandbox_lines("0.1.0", &sandbox);
        assert!(text.contains("sandbox: NOT complete"), "{text}");
        assert!(
            text.contains("missing:\n  it runs outside an AppContainer"),
            "{text}"
        );
    }

    #[test]
    fn a_helper_that_applied_nothing_says_so() {
        let text = sandbox_lines("0.1.0", &Sandbox::default());
        assert!(text.contains("applied: nothing"), "{text}");
        assert!(!text.contains("in short"), "{text}");
    }

    fn parts(list: &[&str]) -> Vec<String> {
        list.iter().map(|part| (*part).to_owned()).collect()
    }

    #[test]
    fn the_full_windows_sandbox_reads_yes_four_times() {
        let short = super::windows_in_short(&parts(&[
            "job",
            "one process",
            "token: integrity 0x1000, primary, elevated false, appcontainer true",
            "appcontainer",
            "no privileges but bypass traverse checking",
            "token after: integrity 0x1000, primary",
        ]));
        assert_eq!(
            short.as_deref(),
            Some("AppContainer yes, job yes, Low integrity yes, privileges removed yes")
        );
    }

    #[test]
    fn the_tester_s_level_one_start_reads_as_what_it_was() {
        // test.6 on a Windows tester's PC: the job and the mitigations only.
        let short = super::windows_in_short(&parts(&[
            "job",
            "one process",
            "job memory 2304 MiB",
            "token: integrity 0x2000, primary, elevated false, appcontainer false, restricted SIDs 0, groups 14, privileges 5",
            "token after: integrity 0x2000, primary, elevated false, appcontainer false, restricted SIDs 0, groups 14, privileges 5",
            "no child processes",
        ]));
        assert_eq!(
            short.as_deref(),
            Some("AppContainer no, job yes, Low integrity no, privileges removed no")
        );
    }

    #[test]
    fn low_integrity_outside_a_container_is_seen_from_the_token_too() {
        let short = super::windows_in_short(&parts(&[
            "job",
            "token after: integrity 0x1000, primary, appcontainer false",
        ]))
        .expect("Windows parts");
        assert!(short.contains("Low integrity yes"), "{short}");
        assert!(short.contains("AppContainer no"), "{short}");
    }

    #[test]
    fn a_linux_report_has_no_windows_summary() {
        assert_eq!(
            super::windows_in_short(&parts(&["landlock v6", "seccomp"])),
            None
        );
    }
}
