use super::*;

impl Session {
    /// Asks a plugin what it draws under one message on screen.
    ///
    /// The instance is started if it isn't up, and the row stays plain until
    /// the answer comes: a decoration the person reads a moment later is worth
    /// more than a row that waits for one.
    pub(super) fn decorate(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        request: yapfast_plugin_api::message::DecorateRequest,
    ) {
        self.activate(shared, plugin);
        let message = ToHelper::Decorate {
            plugin: plugin.clone(),
            request,
        };
        self.request(
            &message,
            DECORATE_TIMEOUT,
            Purpose::Agent {
                what: "a message decoration",
                plugin: plugin.clone(),
                budget: DECORATE_TIMEOUT,
            },
        );
    }

    /// Asks one plugin how a person looks, once for the pair.
    ///
    /// The answer is kept by the application, so this is asked for a person
    /// whose cache entry is missing or stale and not for every row that person
    /// wrote.
    pub(super) fn identity(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        request: yapfast_plugin_api::identity::IdentityRequest,
    ) {
        self.activate(shared, plugin);
        let message = ToHelper::Identity {
            plugin: plugin.clone(),
            request,
        };
        self.request(
            &message,
            IDENTITY_TIMEOUT,
            Purpose::Agent {
                what: "how someone looks",
                plugin: plugin.clone(),
                budget: IDENTITY_TIMEOUT,
            },
        );
    }

    /// Asks one plugin what it badges one person in the member list with.
    ///
    /// The row shows without a badge until the answer comes: a list scrolls
    /// whether or not a plugin has answered, and a badge is worth a frame.
    pub(super) fn decorate_member(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        request: yapfast_plugin_api::message::DecorateMemberRequest,
    ) {
        self.activate(shared, plugin);
        let message = ToHelper::DecorateMember {
            plugin: plugin.clone(),
            request,
        };
        self.request(
            &message,
            DECORATE_TIMEOUT,
            Purpose::Agent {
                what: "a member badge",
                plugin: plugin.clone(),
                budget: DECORATE_TIMEOUT,
            },
        );
    }

    /// Asks one plugin for the colours of one code block.
    ///
    /// Only the blocks of the messages on screen are asked about, and the answer
    /// is kept by the block's content hash, which is why a block that comes back
    /// on screen never asks again.
    pub(super) fn code_block(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        request: yapfast_plugin_api::code::CodeBlockRequest,
    ) {
        self.activate(shared, plugin);
        let message = ToHelper::CodeBlock {
            plugin: plugin.clone(),
            request,
        };
        self.request(
            &message,
            CODE_BLOCK_TIMEOUT,
            Purpose::Agent {
                what: "a code block's colours",
                plugin: plugin.clone(),
                budget: CODE_BLOCK_TIMEOUT,
            },
        );
    }

    /// Hands the interface what a plugin drew under a message, or takes away
    /// what it drew before.
    ///
    /// A tree, an annotation or a list of marks that doesn't check out is
    /// refused where it arrives, and the rest of the answer still stands: the
    /// row stays as it was where the plugin went wrong, and the plugin's page
    /// can say nothing, because a refusal here is a plugin bug rather than a
    /// person's decision.
    pub(super) fn on_decorated(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        message: &str,
        tree: Option<serde_json::Value>,
        mut hide: crate::slots::Hidden,
        said: Said,
    ) {
        let Said {
            blur_label,
            annotation,
            marks,
            author,
            pictures,
            tooltips,
            emoji,
            replace,
            reactions,
            hide_links,
            sticker_links,
        } = said;
        let tree = match tree {
            Some(value) => match serde_json::to_string(&value)
                .map_err(|error| error.to_string())
                .and_then(|text| crate::ui::Tree::parse(&text))
            {
                Ok(mut tree) => {
                    // A decoration is the part its manifest names for the
                    // `message` slot, if it names one.
                    tree.part = shared.registry().entry(plugin).and_then(|entry| {
                        crate::ui::part_id(
                            plugin.as_str(),
                            &entry.manifest.parts,
                            Slot::Message,
                            None,
                        )
                        .unwrap_or_default()
                    });
                    Some(tree)
                }
                Err(refusal) => {
                    tracing::warn!(%plugin, %refusal, "a plugin drew a message decoration Yapfast refused");
                    // Kept as no answer, so the same refusal isn't asked for
                    // again every time the row comes into view.
                    shared.decorated().answered(plugin, message, None);
                    return;
                }
            },
            None => None,
        };
        let (filters, reads) = shared
            .registry()
            .entry(plugin)
            .map_or((false, false), |entry| {
                let permissions = &entry.manifest.permissions;
                (
                    permissions.allows(Capability::MessagesFilter),
                    permissions.allows(Capability::MessagesRead),
                )
            });
        // Hiding is a capability of its own, so a plugin that declared only
        // `decorate` can draw under a row and cannot make it go away.
        if !hide.none() && !filters {
            tracing::warn!(
                %plugin,
                "a plugin asked to hide a message or its media without `messages.filter`"
            );
            hide = crate::slots::Hidden::default();
        }
        // A line under the text and styles over its words are about what the
        // message says, which is `messages.read`'s: a plugin without it was
        // asked with the body left out, and has no words to style.
        // An annotation is a line of the plugin's own under the text, as a
        // tree is: a plugin that read no words can still say "2 more
        // hidden" under a row, so it takes `decorate` alone.
        let mut inline = crate::slots::Inline {
            annotation: annotation.and_then(|value| {
                yapfast_plugin_api::message::Annotation::check(&value)
                    .inspect_err(|refusal| {
                        tracing::warn!(%plugin, %refusal, "a plugin's annotation was refused");
                    })
                    .ok()
            }),
            ..Default::default()
        };
        let about_text = marks.is_some()
            || pictures.is_some()
            || tooltips.is_some()
            || emoji.is_some()
            || replace.is_some();
        if about_text {
            if reads {
                fn checked<T>(
                    plugin: &PluginId,
                    what: &str,
                    value: Option<serde_json::Value>,
                    check: fn(&serde_json::Value) -> Result<Vec<T>, String>,
                ) -> Vec<T> {
                    value
                        .and_then(|value| {
                            check(&value)
                                .inspect_err(|refusal| {
                                    tracing::warn!(%plugin, %refusal, what, "a plugin's decoration part was refused");
                                })
                                .ok()
                        })
                        .unwrap_or_default()
                }
                use yapfast_plugin_api::message::{EmojiSwap, InlinePicture, LinkTip};
                inline.pictures = checked(plugin, "pictures", pictures, InlinePicture::check_all);
                inline.tooltips = checked(plugin, "tooltips", tooltips, LinkTip::check_all);
                inline.emoji = checked(plugin, "emoji", emoji, EmojiSwap::check_all);
                // Changing what a message shows is filtering it: a plugin that
                // may only decorate can't make it say something else.
                if replace.is_some() && !filters {
                    tracing::warn!(
                        %plugin,
                        "a plugin replaced words of a message without `messages.filter`"
                    );
                } else {
                    inline.replace = checked(
                        plugin,
                        "replace",
                        replace,
                        yapfast_plugin_api::message::TextReplace::check_all,
                    );
                }
                inline.marks = marks
                    .and_then(|value| {
                        yapfast_plugin_api::message::Mark::check_all(&value)
                            .inspect_err(|refusal| {
                                tracing::warn!(%plugin, %refusal, "a plugin's marks were refused");
                            })
                            .ok()
                    })
                    .unwrap_or_default();
            } else {
                tracing::warn!(
                    %plugin,
                    "a plugin styled or set pictures into a message without `messages.read`"
                );
            }
        }
        // Badges on the author's line say something about the author, not the
        // text, so they need no capability: each says whose it is on hover.
        inline.author = author
            .and_then(|value| {
                yapfast_plugin_api::message::AuthorBadge::check_all(&value)
                    .inspect_err(|refusal| {
                        tracing::warn!(%plugin, %refusal, "a plugin's author badges were refused");
                    })
                    .ok()
            })
            .unwrap_or_default();
        // What goes on a reaction chip is about who reacted, which the plugin
        // learned from the reactions it may already read: no capability of
        // its own, as the author's badges have none.
        inline.reactions = reactions
            .and_then(|value| {
                yapfast_plugin_api::message::ReactionChip::check_all(&value)
                    .inspect_err(|refusal| {
                        tracing::warn!(%plugin, %refusal, "a plugin's reaction chips were refused");
                    })
                    .ok()
            })
            .unwrap_or_default();
        // Hiding a link's preview, or showing its picture as a sticker, changes
        // what the row shows, as hiding its embeds does: `messages.filter`.
        if hide_links.is_some() || sticker_links.is_some() {
            if filters {
                let links = |value: Option<serde_json::Value>| {
                    value
                        .and_then(|value| {
                            yapfast_plugin_api::message::check_links(&value)
                                .inspect_err(|refusal| {
                                    tracing::warn!(%plugin, %refusal, "a plugin's links were refused");
                                })
                                .ok()
                        })
                        .unwrap_or_default()
                };
                inline.hide_links = links(hide_links);
                inline.sticker_links = links(sticker_links);
            } else {
                tracing::warn!(
                    %plugin,
                    "a plugin hid a link's preview or showed it as a sticker without `messages.filter`"
                );
            }
        }
        // The cover's words ride with the decoration, and only with a cover.
        if hide.blur {
            inline.cover = blur_label;
        }
        // A placeholder is for a hidden row.
        hide.collapse &= hide.row;
        let output = (tree.is_some() || !hide.none() || !inline.is_empty()).then(|| {
            crate::slots::Output::Decorate {
                plugin: plugin.to_string(),
                message: message.to_owned(),
                tree,
                hide,
                inline,
            }
        });
        // Kept under the version and the text it was asked about, so the row
        // coming back into view is answered without the guest.
        let took_back = {
            let mut decorated = shared.decorated();
            decorated.answered(plugin, message, output.clone());
            let drew_before = decorated.drew(plugin, message, output.is_some());
            output.is_none() && drew_before
        };
        match output {
            Some(output) => shared.announce(Notice::Slot(output)),
            // Asked again (after a setting, `ui.redecorate`), a plugin that now
            // draws nothing on a row it drew on takes that back: the empty
            // answer is what clears the row.
            None if took_back => shared.announce(Notice::Slot(crate::slots::Output::Decorate {
                plugin: plugin.to_string(),
                message: message.to_owned(),
                tree: None,
                hide: crate::slots::Hidden::default(),
                inline: crate::slots::Inline::default(),
            })),
            None => {}
        }
    }

    /// Files a plugin's colours for one block, or its silence about it.
    pub(super) fn on_code_block(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        block: &str,
        spans: Option<Vec<yapfast_plugin_api::code::Span>>,
    ) {
        let Some(rank) = shared
            .registry()
            .code_colourers()
            .iter()
            .position(|asking| asking == plugin)
        else {
            return;
        };
        // The helper checks that the spans spell the block, because it is the
        // side holding the request's text; here they are only filed, by a hash,
        // so the cache holds no copy of the code.
        shared.announce(Notice::CodeBlock {
            plugin: plugin.clone(),
            block: block.to_owned(),
            rank,
            spans,
        });
    }

    /// Files a plugin's answer about one person: the application keeps it, and
    /// only the plugin's place in the chain decides whether it wins.
    ///
    /// An answer from a plugin that is no longer enabled is dropped, which is
    /// what a frame that raced a suspend or a disable looks like.
    pub(super) fn on_identity(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        person: &str,
        server: Option<String>,
        identity: Option<yapfast_plugin_api::identity::Identity>,
    ) {
        let Some(rank) = shared
            .registry()
            .identities()
            .iter()
            .position(|asking| asking == plugin)
        else {
            return;
        };
        shared.announce(Notice::Identity {
            plugin: plugin.clone(),
            person: person.to_owned(),
            server,
            rank,
            identity,
        });
    }

    /// Reports the badge a plugin puts beside one person's name in the member
    /// list, or that it answered with none.
    pub(super) fn on_member_decorated(
        &mut self,
        shared: &Shared,
        plugin: &PluginId,
        member: &str,
        badge: Option<serde_json::Value>,
    ) {
        let badge = match badge {
            Some(value) => match crate::slots::Badge::parse(&value) {
                Ok(badge) => Some(badge),
                Err(refusal) => {
                    tracing::warn!(%plugin, %refusal, "a plugin answered with a member badge Yapfast refused");
                    return;
                }
            },
            // An answer of none is kept as such: the person was asked, and
            // scrolling back to them asks nothing again.
            None => None,
        };
        shared.announce(Notice::Slot(crate::slots::Output::MemberBadge {
            plugin: plugin.to_string(),
            member: member.to_owned(),
            badge,
        }));
    }
}

/// What a plugin said about a message's text and author, each part as it
/// wrote it: checked one by one where it arrives.
pub(super) struct Said {
    /// What a blurring plugin's cover says.
    pub blur_label: String,
    pub annotation: Option<serde_json::Value>,
    pub marks: Option<serde_json::Value>,
    pub author: Option<serde_json::Value>,
    pub pictures: Option<serde_json::Value>,
    pub tooltips: Option<serde_json::Value>,
    pub emoji: Option<serde_json::Value>,
    pub replace: Option<serde_json::Value>,
    /// Pictures and words on the message's reaction chips.
    pub reactions: Option<serde_json::Value>,
    /// Links whose previews are hidden.
    pub hide_links: Option<serde_json::Value>,
    /// Links whose pictures show as stickers.
    pub sticker_links: Option<serde_json::Value>,
}
