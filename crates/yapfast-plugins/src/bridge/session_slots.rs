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
        if let yapfast_plugin_api::message::InputEvent::Dismissed { slot } = &input
            && slot == Slot::Dialog.id()
        {
            let now = Instant::now();
            let closed = self.dialog_dismissed.entry(plugin.clone()).or_default();
            closed.retain(|at| now.duration_since(*at) < DIALOG_DISMISSALS_WINDOW);
            closed.push_back(now);
        }
        self.activate(shared, plugin);
        let message = ToHelper::Input {
            plugin: plugin.clone(),
            input,
        };
        self.send_message(&message, FrameKind::Request);
    }

    /// Why `plugin` can't open a dialog now, if it can't: the person closed
    /// its last one under [`DIALOG_REOPEN_PAUSE`] ago, or closed
    /// [`DIALOG_DISMISSALS`] of them inside a minute, and no click of theirs
    /// stands behind this one. A dialog is modal and `ui.open_dialog` needs no
    /// gesture, so without this a plugin could put one back the moment it was
    /// closed and hold the window; with it, Escape always wins. A plugin whose
    /// widget the person just used, or whose command they typed, is answering
    /// them and opens as before.
    fn dialog_refused(&mut self, shared: &Shared, plugin: &PluginId) -> Option<String> {
        if shared.has_gesture(plugin) {
            return None;
        }
        let closed = self.dialog_dismissed.get_mut(plugin)?;
        let now = Instant::now();
        closed.retain(|at| now.duration_since(*at) < DIALOG_DISMISSALS_WINDOW);
        if closed.len() >= DIALOG_DISMISSALS {
            return Some(format!(
                "you closed this plugin's dialog {DIALOG_DISMISSALS} times in a minute, so it                  can't open another until you click something of its own"
            ));
        }
        let last = closed.back()?;
        (now.duration_since(*last) < DIALOG_REOPEN_PAUSE).then(|| {
            format!(
                "you just closed this plugin's dialog: another needs a click of yours, or {}                  seconds",
                DIALOG_REOPEN_PAUSE.as_secs()
            )
        })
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
        shared: &Shared,
        plugin: &PluginId,
        parts: &[PartDecl],
        request: SetSlot,
    ) -> HostReturn {
        self.paint_slot_about(shared, plugin, parts, request, None)
    }

    /// [`Self::paint_slot`], with what the tree is about: a dialog's subject.
    pub(super) fn paint_slot_about(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        parts: &[PartDecl],
        request: SetSlot,
        subject: Option<String>,
    ) -> HostReturn {
        self.paint_slot_locked(shared, plugin, parts, request, subject, false)
    }

    /// [`Self::paint_slot_about`] for a dialog the person can't close
    /// (`lock`), which the caller checked `ui.lock` for.
    pub(super) fn paint_slot_locked(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        parts: &[PartDecl],
        request: SetSlot,
        subject: Option<String>,
        lock: bool,
    ) -> HostReturn {
        if request.slot == Slot::Dialog.id()
            && let Some(reason) = self.dialog_refused(shared, plugin)
        {
            return HostReturn::Denied { reason };
        }
        let Some(slot) = Slot::from_id(&request.slot) else {
            let named: Vec<&str> = Slot::ALL
                .into_iter()
                .filter(|slot| {
                    !matches!(
                        slot,
                        Slot::Message | Slot::ChannelRows | Slot::Tabs | Slot::Column
                    )
                })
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
        if slot == Slot::ChannelRows {
            return HostReturn::Denied {
                reason: "the channel list's rows take marks, not a tree: `ui.mark_row` puts \
                         badges, a tooltip or buttons on one, under `channels.decorate`"
                    .to_owned(),
            };
        }
        if slot == Slot::Tabs {
            return HostReturn::Denied {
                reason: "the tab strip takes tabs, not a tree: `ui.set_tabs` lists them, under \
                         `ui.modify`"
                    .to_owned(),
            };
        }
        if slot == Slot::Column {
            return HostReturn::Denied {
                reason: "the column by the rail takes entries, not a tree: `ui.set_column` \
                         lists them, under `ui.modify`"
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
        tree.lock = lock && slot == Slot::Dialog;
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
        if slot == Slot::ChannelRows {
            return HostReturn::Denied {
                reason: "a row's mark goes with `ui.clear_rows`".to_owned(),
            };
        }
        if slot == Slot::Tabs {
            return HostReturn::Denied {
                reason: "the strip goes with `ui.clear_tabs`".to_owned(),
            };
        }
        if slot == Slot::Column {
            return HostReturn::Denied {
                reason: "the column goes with `ui.clear_column`".to_owned(),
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

    /// A toast of its own (`ui.toast`): its words as the tree's one text cell,
    /// its picture an image cell before it (so the window fetches it as it
    /// fetches any plugin picture), and the rest of what the plugin gave as
    /// the tree's [`ToastCard`](crate::ui::ToastCard). It is the plugin's
    /// drawing in the toast slot named by its `key`, or by a new name, so it
    /// joins the plugin's other toasts rather than replacing them.
    pub(super) fn paint_toast(
        &mut self,
        plugin: &PluginId,
        parts: &[PartDecl],
        request: Line,
        person: Option<yapfast_plugin_api::event::PersonView>,
    ) -> HostReturn {
        let fresh = {
            let toasts = &mut self.painting.toasts;
            move || {
                *toasts += 1;
                format!("n:{toasts}")
            }
        };
        match toast_output(plugin, parts, request, person, fresh) {
            Ok(output) => {
                self.painting.queue(Instant::now(), output);
                answered(SlotDrawn::yes())
            }
            Err(refused) => refused,
        }
    }

    /// A toast another plugin gates (`toast_pre_show`) is held while the
    /// chain answers, and drawn, changed or dropped as it says; one nobody
    /// gates, or the gating plugin's own, is drawn at once. The caller is
    /// answered as if drawn either way: whether another plugin let its toast
    /// through is not its business.
    pub(super) fn toast_or_hold(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        parts: &[PartDecl],
        request: Line,
        person: Option<yapfast_plugin_api::event::PersonView>,
    ) -> HostReturn {
        let chain: Vec<PluginId> = shared
            .registry()
            .chain(HookKind::ToastPreShow)
            .into_iter()
            .filter(|gate| gate != plugin)
            .collect();
        if chain.is_empty() {
            return self.paint_toast(plugin, parts, request, person);
        }
        // What can't be drawn is refused now, not after the chain.
        if let Err(refused) = toast_output(plugin, parts, request.clone(), person.clone(), || {
            String::new()
        }) {
            return refused;
        }
        let toast = HeldToast {
            plugin: plugin.clone(),
            request,
            person,
        };
        let pending = toast.pending();
        let id = shared.hold_toast(toast);
        let budget = HookKind::ToastPreShow.budget();
        let held = HeldSend {
            id,
            draft: Draft {
                room: String::new(),
                body: String::new(),
                reply_to: None,
                attachments: Vec::new(),
                reply_ping: None,
                ..Default::default()
            },
            hook: HookKind::ToastPreShow,
            chain,
            deadline: Instant::now()
                + Duration::from_millis(budget.chain_ms.unwrap_or(budget.per_plugin_ms)),
            switcher: None,
        };
        self.hold(
            shared,
            held,
            HookRequest {
                hook: HookKind::ToastPreShow,
                subject: HookSubject::Toast(pending),
            },
        );
        answered(SlotDrawn::yes())
    }
}

/// A toast of one plugin, held while the plugins that gate toasts answer.
pub(super) struct HeldToast {
    pub(super) plugin: PluginId,
    pub(super) request: Line,
    pub(super) person: Option<yapfast_plugin_api::event::PersonView>,
}

impl HeldToast {
    /// The toast as the chain is asked about it: the title and picture it
    /// would show, person and all.
    pub(super) fn pending(&self) -> yapfast_plugin_api::hook::ToastPending {
        let person = self.person.as_ref();
        yapfast_plugin_api::hook::ToastPending {
            plugin: self.plugin.to_string(),
            kind: "toast".to_owned(),
            title: self
                .request
                .title
                .clone()
                .filter(|title| !title.trim().is_empty())
                .or_else(|| {
                    person.map(|person| {
                        person
                            .display_name
                            .clone()
                            .unwrap_or_else(|| person.name.clone())
                    })
                })
                .unwrap_or_default(),
            text: self.request.text.clone(),
            from: self.request.from.clone().unwrap_or_default(),
            avatar: self
                .request
                .avatar
                .clone()
                .filter(|avatar| !avatar.trim().is_empty())
                .or_else(|| person.and_then(|person| person.avatar.clone()))
                .unwrap_or_default(),
            icon: self.request.icon.clone().unwrap_or_default(),
            room: self.request.room.clone().unwrap_or_default(),
            message: self.request.message.clone().unwrap_or_default(),
            timeout_ms: self.request.timeout_ms,
            sticky: self.request.sticky,
            key: self.request.key.clone().unwrap_or_default(),
            show: true,
        }
    }

    /// Draws it as its plugin posted it, straight to the interface: the
    /// session's frame window has gone by while the chain answered.
    pub(super) fn show(self, shared: &Shared, id: u64) {
        let Some(parts) = shared
            .registry()
            .entry(&self.plugin)
            .filter(|entry| entry.runs())
            .map(|entry| entry.manifest.parts.clone())
        else {
            return;
        };
        if let Ok(output) = toast_output(&self.plugin, &parts, self.request, self.person, || {
            format!("h:{id}")
        }) {
            shared.announce(Notice::Slot(output));
        }
    }

    /// Draws it as the chain answered, or not at all when its `show` is off.
    /// The answer's picture replaces the poster's, an empty one leaving the
    /// toast without.
    pub(super) fn show_as(
        mut self,
        shared: &Shared,
        id: u64,
        answer: yapfast_plugin_api::hook::ToastPending,
    ) {
        if !answer.show {
            return;
        }
        let some = |text: String| (!text.trim().is_empty()).then_some(text);
        self.request.title = some(answer.title);
        self.request.text = answer.text;
        self.request.from = some(answer.from);
        self.request.icon = some(answer.icon);
        self.request.timeout_ms = answer.timeout_ms;
        self.request.sticky = answer.sticky;
        self.request.avatar = some(answer.avatar);
        if self.request.avatar.is_none() {
            // The person's picture would come back for an empty avatar.
            self.person = None;
        }
        self.show(shared, id);
    }
}

/// A toast's drawing (`ui.toast`): its words as the tree's one text cell,
/// its picture an image cell before it (so the window fetches it as it
/// fetches any plugin picture), and the rest of what the plugin gave as the
/// tree's [`ToastCard`](crate::ui::ToastCard). It is the plugin's drawing in
/// the toast slot named by its `key`, or by the name `fresh` gives, so it
/// joins the plugin's other toasts rather than replacing them. What can't be
/// drawn is the answer the caller gets.
fn toast_output(
    plugin: &PluginId,
    parts: &[PartDecl],
    request: Line,
    person: Option<yapfast_plugin_api::event::PersonView>,
    fresh: impl FnOnce() -> String,
) -> Result<slots::Output, HostReturn> {
    // Words the person reads in one glance: a toast shows its first lines.
    fn clipped(text: &str, most: usize) -> String {
        let text = text.trim();
        match text.char_indices().nth(most) {
            Some((cut, _)) => format!("{}\u{2026}", text[..cut].trim_end()),
            None => text.to_owned(),
        }
    }
    let title = request
        .title
        .filter(|title| !title.trim().is_empty())
        .or_else(|| {
            person.as_ref().map(|person| {
                person
                    .display_name
                    .clone()
                    .unwrap_or_else(|| person.name.clone())
            })
        })
        .map(|title| clipped(&title, 120))
        .unwrap_or_default();
    if request.text.trim().is_empty() && title.is_empty() {
        return Err(HostReturn::Error {
            message: "the toast says nothing: give it text or a title".to_owned(),
        });
    }
    let avatar = request
        .avatar
        .filter(|avatar| !avatar.trim().is_empty() && avatar.len() <= 2048)
        .or_else(|| person.and_then(|person| person.avatar))
        .unwrap_or_default();
    {
        let mut rows = Vec::new();
        if !avatar.is_empty() {
            rows.push(
                serde_json::json!({ "cells": [{ "kind": "image", "src": avatar, "text": title }] }),
            );
        }
        // The words, one paragraph: a toast's lines run on.
        let words = clipped(
            &request
                .text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "),
            600,
        );
        if !words.is_empty() {
            rows.push(serde_json::json!({ "cells": [{ "kind": "text", "text": words }] }));
        }
        let mut tree = match crate::ui::Tree::parse_within(
            &serde_json::json!({ "rows": rows }).to_string(),
            Slot::Toast.limits(),
        ) {
            Ok(tree) => tree,
            Err(reason) => {
                return Err(HostReturn::Denied {
                    reason: format!("the toast can't be drawn: {reason}"),
                });
            }
        };
        tree.part =
            crate::ui::part_id(plugin.as_str(), parts, Slot::Toast, None).unwrap_or_default();
        let message = request.message.filter(|message| !message.is_empty());
        tree.click = crate::ui::Click::asked(request.room, request.id).map(|mut click| {
            click.message = message.filter(|_| click.room.is_some());
            Box::new(click)
        });
        tree.toast = Some(Box::new(crate::ui::ToastCard {
            title,
            from: request
                .from
                .map(|from| clipped(&from, 160))
                .unwrap_or_default(),
            avatar,
            icon: request.icon.unwrap_or_default(),
            timeout_ms: if request.sticky {
                Some(0)
            } else {
                request.timeout_ms.map(|ms| ms.clamp(1, Line::LONGEST_MS))
            },
        }));
        tree.subject = Some(
            match request
                .key
                .filter(|key| !key.is_empty() && key.len() <= 128)
            {
                Some(key) => format!("key:{key}"),
                None => fresh(),
            },
        );
        Ok(slots::Output::SetSlot {
            plugin: plugin.to_string(),
            slot: Slot::Toast,
            tree,
        })
    }
}

impl Session {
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

    /// Checks a plugin's mark for a row of the channel list and queues it for
    /// the interface, coalesced as a slot's drawing is.
    pub(super) fn mark_row(&mut self, plugin: &PluginId, request: call::MarkRow) -> HostReturn {
        match row_mark(&request) {
            Ok(mark) => {
                self.painting.queue(
                    Instant::now(),
                    slots::Output::MarkRow {
                        plugin: plugin.to_string(),
                        room: request.room,
                        person: request.person,
                        mark: (!mark.is_empty()).then_some(mark),
                    },
                );
                answered(SlotDrawn::yes())
            }
            Err(reason) => HostReturn::Error {
                message: format!("the row can't be marked: {reason}"),
            },
        }
    }

    /// Queues taking back what a plugin marked, on one room's rows or all.
    pub(super) fn clear_rows(&mut self, plugin: &PluginId, room: Option<String>) -> HostReturn {
        let room = room.filter(|room| !room.is_empty());
        // A mark still waiting for the interface goes before the clear does,
        // so the order the plugin called in is the order drawn.
        self.painting.drawn.retain(|queued| {
            !matches!(queued, slots::Output::MarkRow { plugin: by, room: on, .. }
                if by == plugin.as_str() && room.as_ref().is_none_or(|room| room == on))
        });
        self.painting.queue(
            Instant::now(),
            slots::Output::ClearRows {
                plugin: plugin.to_string(),
                room,
            },
        );
        answered(SlotDrawn::yes())
    }
}

/// A `ui.mark_row` request, checked: the room and person are ids, the badges
/// are member badges, the words are a line each, the buttons have ids and an
/// icon or words. Refused whole with the reason, never cut.
pub(super) fn row_mark(request: &call::MarkRow) -> Result<slots::RowMark, String> {
    let id = |what: &str, value: &str| {
        if value.is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
            Err(format!("its {what} isn't an id"))
        } else {
            Ok(())
        }
    };
    id("room", &request.room)?;
    if let Some(person) = &request.person {
        id("person", person)?;
    }
    if request.badges.len() > call::MarkRow::BADGES {
        return Err(format!(
            "a row takes at most {} badges from one plugin",
            call::MarkRow::BADGES
        ));
    }
    let badges = request
        .badges
        .iter()
        .map(|badge| slots::Badge::parse(badge).map_err(|why| format!("a badge: {why}")))
        .collect::<Result<Vec<_>, _>>()?;
    // A tooltip may run to a few lines, as a voice channel's card does; what
    // a line of words can't hold is left out rather than refused.
    let tooltip = yapfast_plugin_api::text::strip(request.tooltip.as_deref().unwrap_or_default());
    let tooltip = tooltip.trim();
    if tooltip.chars().count() > call::MarkRow::TOOLTIP_CHARS {
        return Err(format!(
            "its tooltip is longer than {} characters",
            call::MarkRow::TOOLTIP_CHARS
        ));
    }
    if tooltip.lines().count() > call::MarkRow::TOOLTIP_LINES {
        return Err(format!(
            "its tooltip is more than {} lines",
            call::MarkRow::TOOLTIP_LINES
        ));
    }
    if request.buttons.len() > call::MarkRow::BUTTONS {
        return Err(format!(
            "a row takes at most {} buttons from one plugin",
            call::MarkRow::BUTTONS
        ));
    }
    let mut buttons = Vec::with_capacity(request.buttons.len());
    for button in &request.buttons {
        if button.id.is_empty() || button.id.len() > call::MarkRow::ID_BYTES {
            return Err(format!(
                "a button's id is 1 to {} bytes",
                call::MarkRow::ID_BYTES
            ));
        }
        let icon = if button.icon.is_empty() {
            String::new()
        } else if crate::ui::ICONS.contains(&button.icon.as_str()) {
            button.icon.clone()
        } else {
            return Err(format!("the icon `{}` isn't one of the kit's", button.icon));
        };
        let label = button.label.trim();
        if label.chars().count() > call::MarkRow::LABEL_CHARS {
            return Err(format!(
                "a button's label is longer than {} characters",
                call::MarkRow::LABEL_CHARS
            ));
        }
        if icon.is_empty() && label.is_empty() {
            return Err("a button needs an icon or a label".to_owned());
        }
        if !label.is_empty() {
            yapfast_plugin_api::text::check(label)
                .map_err(|why| format!("a button's label: {why}"))?;
        }
        buttons.push(slots::RowButton {
            id: button.id.clone(),
            icon,
            label: label.to_owned(),
        });
    }
    Ok(slots::RowMark {
        badges,
        tooltip: tooltip.to_owned(),
        hidden: request.hidden,
        buttons,
        order: request.order,
        name: words(request.name.as_deref(), "name", call::MarkRow::NAME_CHARS)?,
        line: words(request.line.as_deref(), "line", call::MarkRow::LINE_CHARS)?,
        colour: match request.colour.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(code) => Some(
                yapfast_plugin_api::text::colour(code)
                    .ok_or_else(|| format!("its colour `{code}` isn't `#rrggbb`"))?,
            ),
        },
        muted: request.muted,
        section: words(
            request.section.as_deref(),
            "section",
            call::MarkRow::SECTION_CHARS,
        )?,
        section_colour: match request.section_colour.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(code) => Some(
                yapfast_plugin_api::text::colour(code)
                    .ok_or_else(|| format!("its section_colour `{code}` isn't `#rrggbb`"))?,
            ),
        },
    })
}

/// A row's name or line: one line of words, trimmed, refused past `most`
/// characters or with a character that hides or turns text around; empty is
/// none.
fn words(text: Option<&str>, what: &str, most: usize) -> Result<Option<String>, String> {
    let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    if text.chars().count() > most {
        return Err(format!("its {what} is longer than {most} characters"));
    }
    if text.contains('\n') {
        return Err(format!("its {what} is one line"));
    }
    yapfast_plugin_api::text::check(text).map_err(|why| format!("its {what}: {why}"))?;
    Ok(Some(text.to_owned()))
}
