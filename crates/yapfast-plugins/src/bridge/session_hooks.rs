use super::*;

impl Session {
    /// Reports a chain's answer to the application, or fails open.
    pub(super) fn on_hook_done(
        &mut self,
        shared: &Arc<Shared>,
        id: u64,
        outcome: HookOutcome,
        failures: Vec<(PluginId, Fault)>,
        by: Option<PluginId>,
    ) {
        for (plugin, fault) in &failures {
            tracing::warn!(%plugin, reason = %fault.reason, kind = ?fault.kind, "a plugin failed in a hook chain");
        }
        let Some(pending) = self.pending.remove(&id) else {
            // The chain answered after its deadline, and the send has already
            // gone: nothing to do but say so.
            tracing::debug!("a hook chain answered after its budget");
            return;
        };
        let Purpose::Hook(held) = pending.purpose else {
            return;
        };
        // A plugin that must see every message (`on_failure: "block"`, one
        // that encrypts what leaves) and failed, ran late or never got its
        // turn holds the message back: going on without it would send what
        // it guards as the person wrote it.
        let failed: Vec<PluginId> = failures.into_iter().map(|(plugin, _)| plugin).collect();
        if held.blocker(shared, &failed).is_some() {
            held.fail(shared, &failed, "it failed or ran late");
            return;
        }
        // A plugin may stop what is going only where the person granted it.
        // For a message that is `on_failure: "block"`, which needs
        // `messages.intercept` and shows in the review dialog; anyone else's is
        // the fail-open answer, whatever it meant by it. The other chains are
        // the grant itself: a plugin is in the typing chain because
        // `typing.intercept` lets it withhold the indicator, and in the upload
        // chain because `uploads.intercept` lets it drop the file.
        let may_block = match held.hook {
            HookKind::MessagePreSend | HookKind::MessagePreEdit => {
                by.as_ref().is_some_and(|plugin| {
                    shared
                        .registry()
                        .entry(plugin)
                        .is_some_and(|entry| entry.manifest.on_failure.blocks())
                })
            }
            HookKind::TypingPreSend
            | HookKind::AttachmentPreUpload
            | HookKind::ActivityPrePublish
            | HookKind::NotificationPreShow
            | HookKind::ToastPreShow => true,
            // Nothing to stop: a link opens or not as the person chooses, the
            // switcher shows its places either way, and the call closes.
            HookKind::LinkOpen | HookKind::SwitcherRank | HookKind::VoicePreLeave => false,
        };
        match outcome {
            HookOutcome::Block { reason } if may_block => match held.hook {
                HookKind::MessagePreSend | HookKind::MessagePreEdit => {
                    shared.announce(Notice::SendBlocked {
                        id: held.id,
                        reason,
                    });
                }
                // The indicator is simply not sent, and the reason goes to the
                // log rather than the room: the person didn't ask for it.
                HookKind::TypingPreSend => tracing::debug!(
                    plugin = ?by,
                    %reason,
                    "a plugin withheld a typing indicator"
                ),
                HookKind::AttachmentPreUpload => {
                    shared.uploads().release(held.id);
                    shared.announce(Notice::Attachment {
                        id: held.id,
                        name: None,
                        blocked: Some(reason),
                    });
                }
                HookKind::NotificationPreShow => {
                    shared.announce(Notice::More(super::more_calls::MoreNotice::Notification {
                        id: held.id,
                        shown: super::more_calls::Shown::Dropped,
                    }));
                }
                // A toast the bridge held is simply not drawn; one the
                // application holds is told to drop it.
                HookKind::ToastPreShow => match shared.take_toast(held.id) {
                    Some(toast) => tracing::debug!(
                        plugin = ?by,
                        poster = %toast.plugin,
                        %reason,
                        "a plugin kept another's toast from showing"
                    ),
                    None => {
                        shared.announce(Notice::More(super::more_calls::MoreNotice::Toast {
                            id: held.id,
                            shown: super::more_calls::ToastShown::Dropped,
                        }));
                    }
                },
                // None of the activities goes, but the custom status.
                HookKind::ActivityPrePublish => {
                    shared.announce(Notice::More(super::more_calls::MoreNotice::Activity {
                        id: held.id,
                        activities: Some(serde_json::Value::Array(Vec::new())),
                    }));
                }
                HookKind::LinkOpen | HookKind::SwitcherRank | HookKind::VoicePreLeave => {}
            },
            // A plugin can't keep the person in a call: the call closes.
            HookOutcome::Block { .. } if held.hook == HookKind::VoicePreLeave => {
                held.let_go(shared);
            }
            HookOutcome::Block { .. } => {
                tracing::warn!(
                    plugin = %by.as_ref().map_or_else(String::new, PluginId::to_string),
                    "a plugin stopped a message without permission"
                );
                let chain = held.chain.clone();
                held.fail(shared, &chain, "the chain stopped early");
            }
            HookOutcome::Changed(HookSubject::Draft(mut draft))
                if matches!(
                    held.hook,
                    HookKind::MessagePreSend | HookKind::MessagePreEdit
                ) =>
            {
                // The helper keeps the facts already; the parent holds the
                // draft it asked about and doesn't take the helper's word.
                draft.answered(&held.draft);
                shared.announce(Notice::SendReady { id: held.id, draft });
            }
            HookOutcome::Changed(HookSubject::Attachment(attachment))
                if held.hook == HookKind::AttachmentPreUpload =>
            {
                // A plugin that holds the file keeps it past the chain, and
                // says what goes with `uploads.finish`.
                if attachment.hold
                    && let Some(plugin) = by
                    && shared
                        .uploads()
                        .keep(held.id, &plugin, &attachment.name)
                        .is_some()
                {
                    shared.announce(Notice::UploadHeld {
                        id: held.id,
                        plugin,
                        name: attachment.name,
                    });
                    return;
                }
                shared.uploads().release(held.id);
                shared.announce(Notice::Attachment {
                    id: held.id,
                    name: Some(attachment.name),
                    blocked: None,
                });
            }
            HookOutcome::Changed(HookSubject::Link(link)) if held.hook == HookKind::LinkOpen => {
                if let (Some(plugin), Some(offer)) = (by, link.offer)
                    && link.url == held.draft.body
                {
                    match super::types_session::checked_offer(shared, &plugin, &offer) {
                        Ok(()) => shared.announce(Notice::LinkOffer {
                            id: held.id,
                            plugin,
                            label: offer.label,
                            uri: offer.uri,
                        }),
                        Err(why) => {
                            tracing::info!(%plugin, %why, "a plugin's offer to open a link was left out");
                        }
                    }
                }
            }
            HookOutcome::Changed(HookSubject::Switcher(answer))
                if held.hook == HookKind::SwitcherRank =>
            {
                if let (Some(plugin), Some(asked)) = (by, held.switcher.as_ref())
                    && let Some(order) = asked.reordered(&answer)
                {
                    shared.announce(Notice::SwitcherRanked {
                        plugin,
                        query: answer.query,
                        order,
                    });
                }
            }
            HookOutcome::Changed(HookSubject::Activity(activities))
                if held.hook == HookKind::ActivityPrePublish =>
            {
                shared.announce(Notice::More(super::more_calls::MoreNotice::Activity {
                    id: held.id,
                    activities: Some(activities),
                }));
            }
            HookOutcome::Changed(HookSubject::Notification(mut shown))
                if held.hook == HookKind::NotificationPreShow =>
            {
                // Buttons the answering plugin adds are checked as
                // `notify.send`'s are, and are its own: their presses reach
                // it alone. Ones that fail the check are left off, and the
                // rest of the answer stands.
                let buttons = match super::session_calls::checked_buttons(&shown.buttons) {
                    Ok(buttons) => buttons,
                    Err(why) => {
                        tracing::info!(%why, "a notification's buttons were left off");
                        Vec::new()
                    }
                };
                shown.buttons.clear();
                let shown = match by {
                    Some(plugin) if !buttons.is_empty() => super::more_calls::Shown::Buttons(
                        Box::new(shown),
                        plugin.to_string(),
                        buttons,
                    ),
                    _ => super::more_calls::Shown::Changed(Box::new(shown)),
                };
                shared.announce(Notice::More(super::more_calls::MoreNotice::Notification {
                    id: held.id,
                    shown,
                }));
            }
            HookOutcome::Changed(HookSubject::Toast(answer))
                if held.hook == HookKind::ToastPreShow =>
            {
                match shared.take_toast(held.id) {
                    Some(toast) => toast.show_as(shared, held.id, answer),
                    None => {
                        shared.announce(Notice::More(super::more_calls::MoreNotice::Toast {
                            id: held.id,
                            shown: super::more_calls::ToastShown::Changed(Box::new(answer)),
                        }));
                    }
                }
            }
            HookOutcome::Changed(HookSubject::VoiceLeave(_))
                if held.hook == HookKind::VoicePreLeave =>
            {
                held.let_go(shared);
            }
            HookOutcome::Changed(HookSubject::Typing(_)) => {
                // There is nothing in an indicator to change; a chain that
                // answered with one let it go.
                held.let_go(shared);
            }
            HookOutcome::Changed(_) => {
                // A chain answers about the subject it was given; another one
                // means a plugin answered the wrong question, and the subject
                // goes as it was.
                tracing::warn!(hook = %held.hook, "a hook chain answered about something else");
                held.let_go(shared);
            }
            HookOutcome::Unchanged => held.let_go(shared),
        }
    }
}
