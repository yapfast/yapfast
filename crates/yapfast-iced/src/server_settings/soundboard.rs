//! Soundboard in a Discord server's settings: lists the server's sounds with
//! their emoji and uploader, opens the Upload / Edit Sound dialog, and asks
//! before deleting one.

use iced::{
    Alignment, Element, Length, Padding, Size,
    widget::{Space, button, column, container, row, slider, text},
};
use yapfast_core::{
    application::{ServerSettings, SoundInput, SoundboardPage},
    chat::ServerSound,
    i18n::{self, tr},
};

use super::{Event as Settings, View, message, moderation::face};
use crate::{
    app::Message,
    controls::{Kind, action, lit_style},
    fonts::{BOLD, SEMIBOLD},
    form,
    media::{Fit, Shot},
    pictures::Icon,
    style::{rounded, scrollbar},
    widgets::scroll_view,
};

const UPLOADER: f32 = 24.0;
const BUTTON: f32 = 30.0;
const SOUND_DIALOG: f32 = 480.0;
const CONFIRM_DIALOG: f32 = 440.0;
const EMOJI: f32 = 20.0;

fn sound(input: SoundInput) -> Message {
    message(Settings::Soundboard(input))
}

/// The custom emoji and uploader avatars of the sounds listed on
/// Soundboard: at most 48 sounds.
pub(super) fn pictures(page: &SoundboardPage) -> Vec<String> {
    page.sounds
        .iter()
        .flat_map(|item| {
            let avatar = item.user.as_ref().map(|user| user.avatar.clone());
            item.emoji_picture.clone().into_iter().chain(avatar)
        })
        .filter(|url| !url.is_empty())
        .collect()
}

/// How many slots are left, in Discord's words: "Level 2 - 3 Slots of 36
/// available", without the level before the first.
fn slots_left(level: u8, free: usize, slots: usize) -> String {
    let free = i18n::trn("{n} Slot", "{n} Slots", free);
    match level {
        0 => i18n::fill(tr("{0} of {1} available"), &[&free, &slots]),
        level => i18n::fill(
            tr("Level {0} - {1} of {2} available"),
            &[&level, &free, &slots],
        ),
    }
}

impl<'a> View<'a> {
    pub(super) fn soundboard_page(
        self,
        core: &'a ServerSettings,
        page: &'a SoundboardPage,
    ) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let rules = self.cx.app.expression_rules(&core.server);
        let mut head = row![container(form::title(theme, tr("Soundboard"))).width(Length::Fill)]
            .spacing(12)
            .align_y(Alignment::Center);
        if rules.manage || rules.create {
            head = head.push(action(
                theme,
                tr("Upload Sound"),
                Kind::Primary,
                (!page.full()).then(|| sound(SoundInput::Upload)),
            ));
        }
        let mut parts: Vec<Element<'a, Message>> = vec![
            head.into(),
            form::note(
                theme,
                "Upload custom sound reactions that anyone in this server can use. Nitro members \
                 will be able to access these sounds in any server on Discord.",
            ),
        ];
        if page.sounds.is_empty() {
            parts.push(
                column![
                    text(tr("No Sounds"))
                        .size(16)
                        .font(SEMIBOLD)
                        .color(theme.text),
                    text(tr("Get the party started by uploading a sound"))
                        .size(14)
                        .color(theme.muted),
                ]
                .spacing(4)
                .padding([12, 0])
                .into(),
            );
        } else {
            let level = page.settings.premium_tier.min(3);
            parts.push(
                text(slots_left(level, page.free(), page.slots()))
                    .size(14)
                    .font(SEMIBOLD)
                    .color(theme.text)
                    .into(),
            );
            let mut list = column![].spacing(8).width(Length::Fill);
            for item in &page.sounds {
                let can_edit = rules.may_change(item.user_id.as_deref());
                list = list.push(self.sound_row(item, can_edit));
            }
            parts.push(list.into());
        }
        column(parts).spacing(16).width(Length::Fill).into()
    }

    fn sound_row(self, item: &'a ServerSound, can_edit: bool) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let picture = item
            .emoji_picture
            .as_ref()
            .and_then(|url| self.cx.state.pictures.get(url));
        let badge: Element<'a, Message> = match item.form.emoji_name.as_deref() {
            _ if item.emoji_id.is_some() => self.cx.shot(
                Shot::new(picture, Size::new(EMOJI, EMOJI))
                    .animation_kind(crate::layout::AnimationKind::Emoji)
                    .fit(Fit::Contain)
                    .bare(),
            ),
            Some(emoji) => text(emoji).size(EMOJI).color(theme.text).into(),
            None => self
                .cx
                .look
                .glyph(Icon::Soundboard, 18, theme.secondary)
                .into(),
        };
        let mut title = row![
            text(item.form.name.as_str())
                .size(15)
                .font(SEMIBOLD)
                .color(if item.available {
                    theme.text
                } else {
                    theme.muted
                })
                .wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        if !item.available {
            title = title.push(text(tr("Unavailable")).size(12).color(theme.danger));
        }
        let mut left = row![
            container(badge)
                .center_x(32)
                .center_y(32)
                .style(move |_| rounded(theme.raised, 8)),
            container(title).width(Length::Fill).clip(true),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill);
        if let Some(uploader) = &item.user {
            left = left.push(
                row![
                    face(self.cx, &uploader.avatar, &uploader.name, UPLOADER),
                    text(uploader.name.as_str())
                        .size(13)
                        .color(theme.secondary)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            );
        }
        let mut line = row![left].spacing(10).align_y(Alignment::Center);
        if can_edit {
            let icon_btn = |icon: Icon, msg: Message| {
                button(
                    self.cx
                        .look
                        .glyph(icon, 16, theme.secondary)
                        .boxed(BUTTON as u32),
                )
                .padding(0)
                .width(BUTTON)
                .height(BUTTON)
                .on_press(msg)
                .style(lit_style(Some(theme.raised), theme.active, 6.0))
            };
            line = line
                .push(icon_btn(
                    Icon::Pencil,
                    sound(SoundInput::Edit(item.id.clone())),
                ))
                .push(icon_btn(
                    Icon::X,
                    sound(SoundInput::Delete(item.id.clone())),
                ));
        }
        let (ground, edge) = (theme.sidebar, theme.line);
        container(line)
            .padding(Padding::new(10.0).left(12).right(12))
            .width(Length::Fill)
            .style(move |_| crate::style::outlined(ground, edge, 8.0))
            .into()
    }

    /// Delete's question, or the Upload / Edit Sound dialog.
    pub(super) fn soundboard_dialog(
        self,
        page: &'a SoundboardPage,
    ) -> Option<Element<'a, Message>> {
        if let Some(id) = &page.confirm {
            return Some(self.sound_confirm(page, id));
        }
        let draft = page.draft.as_ref()?;
        let theme = self.cx.look.theme;
        let editing = draft.editing.is_some();
        let saving = draft.saving;
        let reading = draft.reading.is_some();
        let mut body = column![
            text(if editing {
                tr("Edit Sound")
            } else {
                tr("Upload a Sound")
            })
            .size(20)
            .font(BOLD)
            .color(theme.text),
        ]
        .spacing(14)
        .padding(16);

        if !editing {
            let has_file = draft.file.is_some();
            let file_note = if reading {
                tr("Reading audio file...")
            } else if has_file {
                draft.file_name.as_str()
            } else {
                tr("Choose a file")
            };
            body = body.push(
                column![
                    form::heading(theme, tr("FILE")),
                    row![
                        container(
                            text(file_note)
                                .size(13)
                                .color(if has_file {
                                    theme.text
                                } else {
                                    theme.secondary
                                })
                                .wrapping(text::Wrapping::None),
                        )
                        .width(Length::Fill)
                        .clip(true),
                        action(
                            theme,
                            tr("Browse"),
                            Kind::Plain,
                            (!saving && !reading).then(|| message(Settings::PickSound)),
                        ),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                ]
                .spacing(6),
            );
        }

        let mut name_field =
            form::entry(theme, "sound-name", tr("e.g.: Airhorn"), &draft.form.name);
        if !saving {
            name_field = name_field
                .on_input(|typed| sound(SoundInput::Name(typed)))
                .on_submit(sound(SoundInput::Save));
        }
        body = body.push(column![form::heading(theme, tr("SOUND NAME")), name_field].spacing(6));

        let volume_pct = draft.form.volume_pct;
        let volume_slider = slider(0u8..=100, volume_pct, move |value| {
            if saving {
                Message::Nothing
            } else {
                sound(SoundInput::Volume(value))
            }
        });
        body = body.push(
            column![
                row![
                    form::heading(theme, tr("SOUND VOLUME")),
                    Space::new().width(Length::Fill),
                    text(format!("{volume_pct}%"))
                        .size(13)
                        .font(SEMIBOLD)
                        .color(theme.text),
                ]
                .align_y(Alignment::Center),
                volume_slider,
            ]
            .spacing(6),
        );

        let emoji_value = draft.form.emoji_name.as_deref().unwrap_or("");
        let mut emoji_field = form::entry(theme, "sound-emoji", tr("Optional emoji"), emoji_value);
        if !saving {
            emoji_field = emoji_field
                .on_input(|typed| sound(SoundInput::Emoji(typed)))
                .on_submit(sound(SoundInput::Save));
        }
        body =
            body.push(column![form::heading(theme, tr("RELATED EMOJI")), emoji_field].spacing(6));

        if let Some(error) = &draft.error {
            body = body.push(form::error(theme, error.as_str()));
        }

        let buttons = row![
            Space::new().width(Length::Fill),
            action(
                theme,
                tr("Cancel"),
                Kind::Ghost,
                (!saving).then(|| sound(SoundInput::Cancel)),
            ),
            action(
                theme,
                if saving {
                    tr("Saving...")
                } else if editing {
                    tr("Save")
                } else {
                    tr("Upload")
                },
                Kind::Primary,
                draft.ready().then(|| sound(SoundInput::Save)),
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center);
        body = body.push(buttons);

        let outside = if saving {
            Message::Nothing
        } else {
            sound(SoundInput::Cancel)
        };
        Some(crate::theme_art::panel_dialog(
            self.cx,
            scroll_view(body).style(scrollbar(theme)),
            SOUND_DIALOG,
            None,
            outside,
        ))
    }

    /// What Discord's client asks before deleting a sound.
    fn sound_confirm(self, page: &'a SoundboardPage, id: &str) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let name = page.sound(id).map_or("", |sound| sound.form.name.as_str());
        let body = column![
            text(i18n::fill(tr("Delete '{}'"), &[&name]))
                .size(20)
                .font(BOLD)
                .color(theme.text),
            text(i18n::fill(
                tr("Are you sure you want to delete {}? This action cannot be undone."),
                &[&name],
            ))
            .size(15)
            .color(theme.secondary),
            row![
                Space::new().width(Length::Fill),
                action(
                    theme,
                    tr("Cancel"),
                    Kind::Ghost,
                    Some(sound(SoundInput::Cancel))
                ),
                action(
                    theme,
                    tr("Delete"),
                    Kind::Danger,
                    Some(sound(SoundInput::ConfirmDelete)),
                ),
            ]
            .spacing(8),
        ]
        .spacing(12)
        .padding(16);
        crate::theme_art::panel_dialog(
            self.cx,
            body,
            CONFIRM_DIALOG,
            None,
            sound(SoundInput::Cancel),
        )
    }
}
