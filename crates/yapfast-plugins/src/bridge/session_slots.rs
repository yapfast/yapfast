use super::*;

impl Session {
    /// Hands a plugin what the person did with something it drew, with
    /// `yf_input`: a menu row it added, a widget it drew, a notice of its that
    /// was closed.
    ///
    /// Nothing answers this, so it goes the way a timer's tick goes: with no id
    /// and nothing to expire. The interface changed when the person clicked, so
    /// waiting on a plugin here would only delay what already happened; a
    /// plugin that wants to be seen says so with a host call or by drawing
    /// again, which is the same thing it does everywhere else.
    pub(super) fn input(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        input: yapfast_plugin_api::message::InputEvent,
    ) {
        self.activate(shared, plugin);
        let message = ToHelper::Input {
            plugin: plugin.clone(),
            input,
        };
        self.send_message(&message, FrameKind::Request);
    }

    /// Draws a tree in a slot, or says why the interface has no place for it.
    ///
    /// Nothing here reaches the interface at once: a drawing joins the frame
    /// that is being gathered, so a plugin that draws on every event still costs
    /// one update per frame.
    ///
    /// `parts` are the names the plugin's manifest gives what it draws: the tree
    /// is drawn as the one it asks for, or the first its slot has.
    pub(super) fn paint_slot(
        &mut self,
        plugin: &PluginId,
        parts: &[PartDecl],
        request: SetSlot,
    ) -> HostReturn {
        self.paint_slot_about(plugin, parts, request, None)
    }

    /// [`Self::paint_slot`], with what the tree is about: a dialog's subject.
    pub(super) fn paint_slot_about(
        &mut self,
        plugin: &PluginId,
        parts: &[PartDecl],
        request: SetSlot,
        subject: Option<String>,
    ) -> HostReturn {
        let Some(slot) = Slot::from_id(&request.slot) else {
            let named: Vec<&str> = Slot::ALL
                .into_iter()
                .filter(|slot| *slot != Slot::Message)
                .map(Slot::id)
                .collect();
            return HostReturn::Denied {
                reason: format!(
                    "Yapfast has no slot called `{}`; the slots are {}",
                    request.slot,
                    named.join(", ")
                ),
            };
        };
        if slot == Slot::Message {
            return HostReturn::Denied {
                reason: "what a plugin draws under a message isn't a slot: it answers \
                         `message.decorate` with a tree for each message it decorates"
                    .to_owned(),
            };
        }
        let mut tree = match crate::ui::Tree::parse_within(&request.tree.to_string(), slot.limits())
        {
            Ok(tree) => tree,
            Err(reason) => {
                return HostReturn::Denied {
                    reason: format!("the tree can't be drawn: {reason}"),
                };
            }
        };
        tree.part = match crate::ui::part_id(plugin.as_str(), parts, slot, request.part.as_deref())
        {
            Ok(part) => part,
            Err(reason) => {
                return HostReturn::Denied {
                    reason: format!("the tree can't be drawn: {reason}"),
                };
            }
        };
        let person = request
            .person
            .filter(|person| !person.is_empty() && person.len() <= 512);
        if person.is_some() && !slot.per_person() {
            return HostReturn::Denied {
                reason: format!(
                    "`person` names whose profile a tree is for, in `profile.badges` and \
                     `profile.section`; `{}` is drawn once for everyone",
                    slot.id()
                ),
            };
        }
        tree.subject = if slot.per_person() {
            person
        } else {
            subject.filter(|subject| !subject.is_empty() && subject.len() <= 512)
        };
        self.painting.queue(
            Instant::now(),
            slots::Output::SetSlot {
                plugin: plugin.to_string(),
                slot,
                tree,
            },
        );
        answered(SlotDrawn::yes())
    }

    /// Takes a plugin's tree out of a slot.
    pub(super) fn clear_paint(
        &mut self,
        plugin: &PluginId,
        slot: &str,
        person: Option<String>,
    ) -> HostReturn {
        let Some(slot) = Slot::from_id(slot) else {
            return HostReturn::Denied {
                reason: format!("Yapfast has no slot called `{slot}`"),
            };
        };
        if slot == Slot::Message {
            return HostReturn::Denied {
                reason: "a decoration goes away by answering `message.decorate` with no tree \
                         for that message"
                    .to_owned(),
            };
        }
        self.painting.queue(
            Instant::now(),
            slots::Output::ClearSlot {
                plugin: plugin.to_string(),
                slot,
                subject: person.filter(|_| slot.per_person()),
            },
        );
        answered(SlotDrawn::yes())
    }

    /// A line for the person under the plugin's name, in the banner slot or the
    /// toast's.
    pub(super) fn paint_line(
        &mut self,
        plugin: &PluginId,
        parts: &[PartDecl],
        slot: Slot,
        text: &str,
        icon: &str,
        click: Option<Box<crate::ui::Click>>,
    ) -> HostReturn {
        if text.trim().is_empty() {
            return HostReturn::Error {
                message: "the line to show is empty".to_owned(),
            };
        }
        let tree = serde_json::json!({
            "rows": [{ "cells": [{ "kind": "text", "text": text, "icon": icon }] }]
        });
        let mut tree = match crate::ui::Tree::parse(&tree.to_string()) {
            Ok(tree) => tree,
            Err(reason) => {
                return HostReturn::Denied {
                    reason: format!("the line can't be drawn: {reason}"),
                };
            }
        };
        // A line names no part, so it is the first its slot has, if any.
        tree.part = crate::ui::part_id(plugin.as_str(), parts, slot, None).unwrap_or_default();
        tree.click = click;
        self.painting.queue(
            Instant::now(),
            slots::Output::SetSlot {
                plugin: plugin.to_string(),
                slot,
                tree,
            },
        );
        answered(SlotDrawn::yes())
    }
}
