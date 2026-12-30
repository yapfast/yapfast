//! Installed plugins' settings in Settings' own search: what the search box
//! finds in their forms by label and description, and the plugin page it
//! opens, scrolled to the setting and marking it.

use iced::{
    Color, Element, Rectangle, Task, Vector,
    advanced::widget::{
        Id, Operation,
        operation::{Outcome, Scrollable, scrollable::AbsoluteOffset},
    },
    widget::container,
};
use yapfast_core::plugins::page;
use yapfast_core::plugins::settings::Kind as SettingKind;

use crate::{app::Message, form, look::Look, pictures::Icon, theme::Theme};

/// The prefix of a setting row's id on a plugin's page: the search scrolls to
/// `FOUND_SETTING` + its key.
pub const FOUND_SETTING: &str = "plugin-setting:";

/// One setting the search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundSetting {
    pub plugin: String,
    /// The plugin's name, which the results show as the setting's section.
    pub name: String,
    /// Whether the plugin is on. One that is off is listed muted: its
    /// settings still save and apply once it is turned on.
    pub on: bool,
    pub key: String,
    pub label: String,
}

/// The settings of the installed plugins whose label or description has
/// every word of `query` in it, the plugins that are on first and each
/// plugin's in its form's order. Headings, hidden settings and those their
/// form doesn't show now (a `show` test that fails) aren't listed: the page
/// has no row to open at.
pub fn found_settings(view: &page::View, query: &str) -> Vec<FoundSetting> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for on in [true, false] {
        for plugin in view.installed.iter().filter(|plugin| plugin.enabled == on) {
            let form = &plugin.settings;
            let states = form.schema.states(&form.values);
            for (setting, state) in form.schema.settings.iter().zip(states) {
                if setting.hidden
                    || !state.shown
                    || matches!(setting.kind, SettingKind::Heading)
                    || setting.label.is_empty()
                {
                    continue;
                }
                let haystack = format!("{} {}", setting.label, setting.description).to_lowercase();
                if words.iter().all(|word| haystack.contains(word.as_str())) {
                    found.push(FoundSetting {
                        plugin: plugin.id.clone(),
                        name: plugin.name.clone(),
                        on,
                        key: setting.key.clone(),
                        label: setting.label.clone(),
                    });
                }
            }
        }
    }
    found
}

/// A found setting in Settings' column, drawn as a section's row
/// (`sheet::nav_row`): the plugins' icon and the setting's label, cut with
/// "…" where a long label doesn't fit. One whose plugin is off is in the
/// faint ink, as the plugin reads where it is listed off, and is still a
/// click away, since its settings save while it is.
pub fn result_row<'a>(
    look: Look<'a>,
    label: String,
    on: bool,
    height: f32,
    press: Message,
) -> Element<'a, Message> {
    use iced::widget::{button, row};
    let theme = look.theme;
    let ink = if on { theme.muted } else { theme.faint };
    let hover = theme.hover;
    button(
        container(
            row![
                // ytheme-ok as sheet::nav_row draws a section's icon
                look.glyph(Icon::Plugins, 20, if on { theme.faint } else { ink }),
                crate::elide::elide(label)
                    .size(theme.type_size("body", 15.0))
                    .font(crate::fonts::MEDIUM)
                    .color(ink)
            ]
            .spacing(form::TIGHT)
            .align_y(iced::Alignment::Center),
        )
        .height(iced::Length::Fill)
        .align_y(iced::Alignment::Center)
        .clip(true),
    )
    .padding([0.0, form::TIGHT])
    .width(iced::Length::Fill)
    .height(height)
    .on_press(press)
    .style(move |_, status| button::Style {
        background: crate::controls::lights(status).then(|| hover.into()),
        border: iced::Border::default().rounded(theme.surface_radius("nav", 6.0)),
        ..button::Style::default()
    })
    .into()
}

/// A setting's row on its plugin's page, with the id the search scrolls to,
/// on the tint a message jumped to has while it is the one found.
pub(super) fn marked<'a>(
    theme: &Theme,
    key: &str,
    found: bool,
    row: Element<'a, Message>,
) -> Element<'a, Message> {
    let tint = Color {
        a: 0.14,
        ..theme.accent
    };
    let radius = theme.surface_radius("card", form::TIGHT);
    // Found, it takes a little room around it, so its words don't touch
    // the tint's edge.
    let room = if found {
        iced::Padding::from([form::TIGHT / 2.0, form::TIGHT])
    } else {
        iced::Padding::ZERO
    };
    container(row)
        .id(Id::from(format!("{FOUND_SETTING}{key}")))
        .padding(room)
        .style(move |_| {
            if found {
                container::Style {
                    background: Some(tint.into()),
                    border: iced::Border::default().rounded(radius),
                    ..container::Style::default()
                }
            } else {
                container::Style::default()
            }
        })
        .into()
}

/// Scrolls the settings page so the setting `key` sits near its top, once
/// the page it is on is laid out.
pub fn reveal(key: &str) -> Task<Message> {
    iced_runtime::task::widget(Reveal {
        target: Id::from(format!("{FOUND_SETTING}{key}")),
        page: Id::new(crate::settings::PAGE),
        at: None,
        top: None,
    })
}

/// Finds the setting's row and the page's content in one pass, then scrolls
/// in the next.
struct Reveal {
    target: Id,
    page: Id,
    at: Option<f32>,
    top: Option<f32>,
}

impl Operation<Message> for Reveal {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Message>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if id == Some(&self.target) {
            self.at = Some(bounds.y);
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        _bounds: Rectangle,
        content_bounds: Rectangle,
        _translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.page) {
            self.top = Some(content_bounds.y);
        }
    }

    fn finish(&self) -> Outcome<Message> {
        let (Some(at), Some(top)) = (self.at, self.top) else {
            return Outcome::None;
        };
        // A page's own top margin stays above it, as the page opens with.
        let offset = (at - top - form::PAGE_TOP).max(0.0);
        Outcome::Chain(Box::new(
            iced::advanced::widget::operation::scrollable::scroll_to(
                self.page.clone(),
                AbsoluteOffset {
                    x: None,
                    y: Some(offset),
                },
            ),
        ))
    }
}
