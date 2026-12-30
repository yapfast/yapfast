//! My Account: this account's card with its profile and status, reconnect
//! and sign out; and what the account's buttons do, the blocked list's
//! Show more among them.

use iced::{
    Alignment, Element, Length,
    widget::{Space, column, row, text},
};
use yapfast_core::{application::Action, chat::RelationshipChange, i18n::tr};

use super::{AccountEvent, UsernameDraft, account_message};
use crate::settings::{Event, Page, Settings};
use crate::{
    app::Message,
    controls::{Kind, action, field},
    ctx::{Cx, Request, Screen},
    fonts::BOLD,
    form::{self},
    people::StatusInk,
    pictures::Icon,
};

/// The new username's field in the "Change your username" dialog, which
/// takes the keys as the dialog opens.
pub(in crate::settings) const USERNAME_FIELD: &str = "account-username";

/// The Discord account's blocked list shows five more at a time.
pub(in crate::settings) const BLOCKED_STEP: usize = 5;

impl Settings {
    /// The username dialog closes once Discord took the name it sent.
    pub fn account_sync(&mut self, cx: &mut Cx<'_>) {
        if let Some(draft) = &self.username_draft
            && draft.submitted
            && !cx.state().username_saving
            && cx.state().username_error.is_none()
        {
            self.username_draft = None;
            cx.touch();
        }
    }

    pub(in crate::settings) fn account_event(&mut self, event: AccountEvent, cx: &mut Cx<'_>) {
        let action = match event {
            AccountEvent::Reconnect => Action::RetrySync,
            AccountEvent::CustomStatus => {
                cx.request(Request::Close(Screen::Settings));
                Action::OpenStatusEditor
            }
            AccountEvent::EditUsername => {
                let current = cx.state().account_username.clone().unwrap_or_default();
                self.username_draft = Some(UsernameDraft {
                    username: current,
                    password: String::new(),
                    submitted: false,
                });
                Action::ClearUsernameError
            }
            // It stays open while Discord answers, as Discord's does.
            AccountEvent::CancelUsername => {
                if cx.state().username_saving {
                    return;
                }
                self.username_draft = None;
                Action::ClearUsernameError
            }
            AccountEvent::UsernameInput(value) => {
                if let Some(draft) = &mut self.username_draft {
                    draft.username = value;
                    draft.submitted = false;
                }
                Action::ClearUsernameError
            }
            AccountEvent::PasswordInput(value) => {
                if let Some(draft) = &mut self.username_draft {
                    draft.password = value;
                    draft.submitted = false;
                }
                Action::ClearUsernameError
            }
            AccountEvent::SaveUsername => {
                let Some(draft) = &mut self.username_draft else {
                    return;
                };
                draft.submitted = true;
                Action::ChangeUsername {
                    username: draft.username.clone(),
                    password: draft.password.clone(),
                }
            }
            AccountEvent::SignOut => {
                cx.request(Request::Close(Screen::Settings));
                Action::Logout
            }
            AccountEvent::Unlink => Action::UnlinkDiscord,
            AccountEvent::Unblock(user) => Action::ChangeRelationship {
                user,
                change: RelationshipChange::Unblock,
                location: "ContextMenu",
            },
            AccountEvent::MoreBlocked => {
                self.blocked_shown += BLOCKED_STEP;
                return;
            }
            AccountEvent::Unignore(user) => Action::ChangeRelationship {
                user,
                change: RelationshipChange::Unignore,
                location: "ContextMenu",
            },
            AccountEvent::MoreIgnored => {
                self.ignored_shown += BLOCKED_STEP;
                return;
            }
            AccountEvent::Open(page) => {
                crate::browser::open(page);
                return;
            }
        };
        cx.dispatch(action);
    }
}

impl<'a> Page<'a> {
    /// Discord's "Change your username" dialog over Settings, while its
    /// Edit is open: the new username, the current password, and Done.
    pub(in crate::settings) fn username_dialog(self) -> Option<Element<'a, Message>> {
        let draft = self.s.username_draft.as_ref()?;
        let theme = self.cx.look.theme;
        let state = self.cx.state;
        let saving = state.username_saving;
        let save = (!saving && !draft.username.trim().is_empty() && !draft.password.is_empty())
            .then(|| account_message(AccountEvent::SaveUsername));
        let cancel = account_message(AccountEvent::CancelUsername);
        let mut username = field(theme, USERNAME_FIELD, "", &draft.username, false, !saving);
        let mut password = field(
            theme,
            "account-password",
            "",
            &draft.password,
            true,
            !saving,
        );
        if !saving {
            username = username
                .on_input(|value| account_message(AccountEvent::UsernameInput(value)))
                .on_submit_maybe(save.clone());
            password = password
                .on_input(|value| account_message(AccountEvent::PasswordInput(value)))
                .on_submit_maybe(save.clone());
        }
        let mut body = column![
            self.cx
                .look
                .dialog_head(tr("Change your username"), cancel.clone()),
            form::note(
                theme,
                tr("Enter a new username and your existing password.")
            ),
            column![
                form::heading(theme, tr("USERNAME")),
                self.cx.cover_any(
                    &[
                        crate::privacy::Detail::Usernames,
                        crate::privacy::Detail::Account
                    ],
                    username
                ),
                form::note(
                    theme,
                    tr("Please only use numbers, letters, underscores _ , or periods.")
                ),
            ]
            .spacing(8),
            column![form::heading(theme, tr("CURRENT PASSWORD")), password].spacing(8),
        ]
        .spacing(16)
        .padding(20);
        if let Some(error) = &state.username_error {
            body = body.push(form::error(theme, error.as_str()).width(Length::Fill));
        }
        body = body.push(
            row![
                Space::new().width(Length::Fill),
                action(
                    theme,
                    tr("Cancel"),
                    Kind::Ghost,
                    (!saving).then(|| cancel.clone())
                ),
                action(
                    theme,
                    if saving { tr("Saving...") } else { tr("Done") },
                    Kind::Primary,
                    save
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
        let width = (self.cx.look.window.width - 48.0).min(440.0);
        Some(crate::dialog::dialog(theme, body.into(), width, cancel))
    }

    /// Two cards. Account: who's signed in, with Edit profile, the Discord
    /// username and the custom status. This device: where the login is
    /// kept, Reconnect while offline, and signing out.
    pub(in crate::settings) fn account_page(self) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let state = self.cx.state;
        let account = self.cx.account;
        let linked = self.linked();
        let ink = crate::theme::rgb(theme.text);
        let avatar = self.cx.face(
            crate::pictures::Face::new(account.avatar.as_deref(), &account.name, 64.0)
                .decoration(state.account_decoration.as_deref(), false),
        );
        let identity = row![
            account.viewable_avatar(avatar),
            column![
                self.cx.cover_name(
                    &account.name,
                    Some(&account.username),
                    text(account.name.as_str())
                        .size(20)
                        .font(BOLD)
                        .color(theme.text)
                        .wrapping(text::Wrapping::None)
                ),
                self.cx.cover(
                    crate::privacy::Detail::Statuses,
                    self.cx
                        .status_line(&account.status, StatusInk::under_name(theme, 1.0))
                )
            ]
            .spacing(2)
            .width(Length::Fill)
        ]
        .push(linked.then(|| {
            action(
                theme,
                tr("Edit profile"),
                Kind::Plain,
                Some(crate::app::settings(Event::EditProfile)),
            )
            .small()
            .icon(look.icon(Icon::UserPen, 16, ink))
        }))
        .spacing(16)
        .align_y(Alignment::Center);
        let mut card = form::section(tr("Account")).push(form::padded(
            self.cx.cover(crate::privacy::Detail::Account, identity),
        ));
        if linked && !state.preview {
            card = card.push(
                form::setting(tr("Username"))
                    .hint(
                        if self.cx.privacy.covers(crate::privacy::Detail::Usernames)
                            || self.cx.privacy.covers(crate::privacy::Detail::Account)
                        {
                            tr("Hidden by streamer mode")
                        } else {
                            state.account_username.as_deref().unwrap_or(tr("Not set"))
                        },
                    )
                    .end(
                        action(
                            theme,
                            tr("Edit"),
                            Kind::Plain,
                            Some(account_message(AccountEvent::EditUsername)),
                        )
                        .small(),
                    )
                    .view(look),
            );
        }
        if linked {
            card = card.push(
                form::setting(tr("Custom status"))
                    .hint(tr("The line and emoji under your name."))
                    .end(
                        action(
                            theme,
                            if state.custom_status.is_some() {
                                tr("Change custom status")
                            } else {
                                tr("Set a custom status")
                            },
                            Kind::Plain,
                            Some(account_message(AccountEvent::CustomStatus)),
                        )
                        .small()
                        .icon(look.icon(Icon::SmilePlus, 16, ink)),
                    )
                    .view(look),
            );
        }
        let mut device = form::section(tr("This device"));
        if let Some(storage) = state.storage {
            device = device.push(
                form::setting(tr("Where your login is kept"))
                    .hint(tr(storage))
                    .view(look),
            );
        }
        if !state.preview && !state.online {
            device = device.push(
                form::setting(tr("Yapfast is offline"))
                    .hint(tr("Reconnect asks Discord to try again now."))
                    .end(
                        action(
                            theme,
                            tr("Reconnect"),
                            Kind::Plain,
                            (!state.busy).then_some(account_message(AccountEvent::Reconnect)),
                        )
                        .small()
                        .icon(look.icon(Icon::Refresh, 16, ink)),
                    )
                    .view(look),
            );
        }
        let leave = if state.preview {
            form::setting(tr("You're in the preview")).end(
                action(
                    theme,
                    tr("Back to sign in"),
                    Kind::Plain,
                    Some(account_message(AccountEvent::SignOut)),
                )
                .small()
                .icon(look.icon(Icon::LogOut, 16, ink)),
            )
        } else {
            form::setting(tr("Sign out of Yapfast"))
                .hint(tr("Leave this account on this device."))
                .end(
                    action(
                        theme,
                        tr("Sign out"),
                        Kind::Danger,
                        (!state.busy && state.sending.is_none())
                            .then_some(account_message(AccountEvent::SignOut)),
                    )
                    .small()
                    .icon(look.icon(
                        Icon::LogOut,
                        16,
                        crate::theme::rgb(theme.on_danger),
                    )),
                )
        };
        device = device.push(leave.view(look));
        form::sections(card.view(look).into_iter().chain(device.view(look)))
    }
}
