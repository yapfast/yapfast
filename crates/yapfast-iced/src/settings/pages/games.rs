//! Game Activity: the games Yapfast knows and the ones added by hand.

use std::path::Path;

use iced::{
    Alignment, Element, Length, Task,
    widget::{column, row, text},
};
use yapfast_core::application::Action;

use super::{GameDraft, GameEvent, GameField};
use crate::settings::{Card, Event, Key, Page, Settings};
use crate::{
    app::{App, Message},
    controls::{Kind, action},
    ctx::{Cx, Request},
    form,
    layout::{BlockedGame, GameExecutablePref},
};
use yapfast_core::i18n::tr;

/// A custom game's name, at its longest.
pub(super) const GAME_NAME: usize = 128;

pub(super) fn game_message(event: GameEvent) -> Message {
    crate::app::settings(Event::Game(event))
}

/// Saves a game: executable and name are required, without line breaks; the
/// name at most 128 characters. An image URL/key may be given with a Discord
/// application ID so the activity can show it. Another entry for the same
/// executable gives way to this one. False when it can't be saved.
pub fn save_game(
    games: &mut Vec<GameExecutablePref>,
    editing: Option<usize>,
    executable: &str,
    name: &str,
    image: &str,
    application_id: &str,
) -> bool {
    let (executable, name, image, application_id) = (
        executable.trim(),
        name.trim(),
        image.trim(),
        application_id.trim(),
    );
    let valid_text = |text: &str, max_len: usize, max_chars: usize| {
        !text.is_empty()
            && text.len() <= max_len
            && text.chars().count() <= max_chars
            && !text.chars().any(char::is_control)
    };
    if !valid_text(executable, 4096, 4096) || !valid_text(name, 512, GAME_NAME) {
        return false;
    }
    if image.len() > 4096
        || application_id.len() > 64
        || image.chars().any(char::is_control)
        || application_id.chars().any(char::is_control)
    {
        return false;
    }
    if !application_id.is_empty() && !application_id.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    // An image needs an application to resolve it through Discord.
    if !image.is_empty() && application_id.is_empty() {
        return false;
    }
    let editing = editing.filter(|&index| index < games.len());
    let same = games
        .iter()
        .position(|other| other.executable == executable)
        .filter(|&same| Some(same) != editing);
    let entry = GameExecutablePref {
        executable: executable.to_owned(),
        name: name.to_owned(),
        image: image.to_owned(),
        application_id: application_id.to_owned(),
    };
    match (editing, same) {
        (Some(index), same) => {
            games[index] = entry;
            if let Some(same) = same {
                games.remove(same);
            }
        }
        (None, Some(same)) => games[same] = entry,
        (None, None) => games.push(entry),
    }
    true
}

/// Adds a program or game this device never shows as the game played: an
/// executable, a file name or a full path, or the name shown after Playing.
/// Without line breaks, of at most 4096 bytes; one already listed, in any
/// case, isn't added twice, and is turned on if it was off. False when it can't be kept.
pub fn add_blocked(blocked: &mut Vec<BlockedGame>, entry: &str) -> bool {
    let entry = entry.trim();
    if entry.is_empty() || entry.len() > 4096 || entry.chars().any(char::is_control) {
        return false;
    }
    match blocked
        .iter_mut()
        .find(|other| other.name.eq_ignore_ascii_case(entry))
    {
        // Listed already, perhaps turned off: it is on again.
        Some(listed) => listed.on = true,
        None => blocked.push(BlockedGame {
            name: entry.to_owned(),
            on: true,
        }),
    }
    true
}

/// The executable kept for a file chosen in the system's dialog: its whole
/// path, with links followed as the running program's path has them, so
/// it's this one game and not every program of that name. A Windows
/// program chosen elsewhere runs under Wine, which names it by a path of
/// its own (`C:\…` or `Z:\…`), so only its file name is kept.
pub fn picked_executable(path: &Path, windows: bool) -> Option<String> {
    let exe = path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"));
    let kept = if exe && !windows {
        path.file_name()?.to_str()?.to_owned()
    } else {
        path.to_str()?.to_owned()
    };
    (!kept.chars().any(char::is_control)).then_some(kept)
}

/// The text after Playing a chosen file suggests: its name without the
/// extension, at most 128 characters.
fn suggested_name(executable: &str) -> String {
    let file = executable.rsplit(['/', '\\']).next().unwrap_or(executable);
    let stem = match file.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => file,
    };
    stem.chars().take(GAME_NAME).collect()
}

/// The system's file dialog for an executable for `field`:
/// `GameEvent::Picked` with it, or nothing if it's closed.
fn browse(field: GameField) -> Task<Message> {
    let title = match field {
        GameField::Custom => "Choose a game",
        GameField::Blocked => "Choose a program never shown as a game",
    };
    Task::perform(
        async move {
            let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
            if cfg!(target_os = "windows") {
                dialog = dialog
                    .add_filter("Programs", &["exe"])
                    .add_filter("All files", &["*"]);
            }
            let file = dialog.pick_file().await?;
            let path = file.path();
            // Links are followed as the running program's path has them.
            let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
            picked_executable(&path, cfg!(target_os = "windows"))
        },
        move |picked| match picked {
            Some(executable) => game_message(GameEvent::Picked(field, executable)),
            None => Message::Nothing,
        },
    )
}

impl GameDraft {
    /// The custom game's fields cleared, and what is being written for the
    /// games never shown left as it is.
    fn clear_game(&mut self) {
        *self = GameDraft {
            blocked: std::mem::take(&mut self.blocked),
            blocked_invalid: self.blocked_invalid,
            ..Default::default()
        };
    }
}

impl Settings {
    pub(in crate::settings) fn game_event(
        &mut self,
        event: GameEvent,
        cx: &mut Cx<'_>,
    ) -> Task<Message> {
        let draft = &mut self.game;
        match event {
            GameEvent::Show(on) => cx.dispatch(Action::ShowGame(on)),
            GameEvent::History(user, on) => {
                if cx.state().preview || cx.state().discord_user.as_ref() != Some(&user) {
                    return Task::none();
                }
                let accounts = &mut cx.layout.prefs.discord_activity_history;
                let choices = std::sync::Arc::make_mut(accounts);
                if on {
                    choices.insert(user);
                } else {
                    choices.remove(&user);
                }
                let accounts = accounts.clone();
                cx.keep("discord_activity_history", &accounts);
                cx.dispatch(Action::ActivityHistory(accounts));
            }
            GameEvent::Executable(text) => draft.executable = text,
            GameEvent::Name(text) => draft.name = text,
            GameEvent::Image(text) => draft.image = text,
            GameEvent::ApplicationId(text) => draft.application_id = text,
            GameEvent::Browse(field) => return browse(field),
            GameEvent::Picked(GameField::Custom, executable) => {
                if draft.name.trim().is_empty() {
                    draft.name = suggested_name(&executable);
                }
                draft.executable = executable;
                draft.invalid = false;
                cx.touch();
            }
            GameEvent::Picked(GameField::Blocked, executable) => {
                draft.blocked = executable;
                draft.blocked_invalid = false;
                cx.touch();
            }
            GameEvent::Edit(index) => {
                if let Some(game) = cx.layout.prefs.game_executables.get(index) {
                    *draft = GameDraft {
                        executable: game.executable.clone(),
                        name: game.name.clone(),
                        image: game.image.clone(),
                        application_id: game.application_id.clone(),
                        editing: Some(index),
                        invalid: false,
                        ..std::mem::take(draft)
                    };
                }
            }
            GameEvent::Remove(index) => {
                draft.clear_game();
                let games = &mut cx.layout.prefs.game_executables;
                if index < games.len() {
                    games.remove(index);
                    games_changed(cx);
                }
            }
            GameEvent::Cancel => draft.clear_game(),
            GameEvent::Save => {
                let editing = draft.editing;
                let saved = save_game(
                    &mut cx.layout.prefs.game_executables,
                    editing,
                    &draft.executable,
                    &draft.name,
                    &draft.image,
                    &draft.application_id,
                );
                if saved {
                    draft.clear_game();
                    games_changed(cx);
                } else {
                    draft.invalid = true;
                }
            }
            GameEvent::Blocked(text) => {
                draft.blocked = text;
                draft.blocked_invalid = false;
            }
            GameEvent::Block => {
                if add_blocked(&mut cx.layout.prefs.blocked_games, &draft.blocked) {
                    draft.blocked.clear();
                    draft.blocked_invalid = false;
                    blocked_changed(cx);
                } else {
                    draft.blocked_invalid = true;
                }
            }
            GameEvent::Detected => cx.request(Request::DetectedGamesMenu),
            GameEvent::ToggleBlocked(index) => {
                if let Some(game) = cx.layout.prefs.blocked_games.get_mut(index) {
                    game.on = !game.on;
                    blocked_changed(cx);
                }
            }
            GameEvent::Unblock(index) => {
                let blocked = &mut cx.layout.prefs.blocked_games;
                if index < blocked.len() {
                    blocked.remove(index);
                    blocked_changed(cx);
                }
            }
        }
        Task::none()
    }
}

/// Keeps the custom games, and detection takes them at once.
fn games_changed(cx: &Cx<'_>) {
    let games = &cx.layout.prefs.game_executables;
    cx.keep("game_executables", games);
    yapfast_core::discord::set_custom_games(games.iter().map(|g| {
        (
            g.executable.clone(),
            g.name.clone(),
            g.image.clone(),
            g.application_id.clone(),
        )
    }));
}

/// The menu of the games detection has taken the running programs for, at
/// `at`, one of which is chosen never to be shown, so it isn't typed.
pub fn open_detected_games_menu(app: &mut App, at: iced::Point) -> iced::Task<Message> {
    use crate::menus::{Menu, MenuAct, MenuRow};
    let names = yapfast_core::discord::detected_games();
    let rows = if names.is_empty() {
        vec![MenuRow {
            disabled: true,
            ..MenuRow::plain(MenuAct::BlockGame, tr("No game detected right now"))
        }]
    } else {
        names
            .into_iter()
            .map(|name| MenuRow::plain(MenuAct::BlockGame, name.clone()).key(name))
            .collect()
    };
    app.win.menu = Some(Menu::new(at, rows));
    iced::widget::operation::focus(crate::app::NOBODY)
}

/// Never shows the game named `name`, chosen in the detected games' menu.
pub fn block_game(app: &mut App, name: &str) {
    let cx = crate::ctx::cx!(app);
    if add_blocked(&mut cx.layout.prefs.blocked_games, name) {
        blocked_changed(&cx);
    }
}

/// Keeps the games never shown, and detection takes them at once.
fn blocked_changed(cx: &Cx<'_>) {
    cx.keep("blocked_games", &cx.layout.prefs.blocked_games);
    cx.layout.prefs.apply_blocked_games();
}

impl<'a> Page<'a> {
    pub(in crate::settings) fn games_page(self) -> Element<'a, Message> {
        let settings = self.s;
        let theme = self.cx.look.theme;
        let state = self.cx.state;
        let linked = self.linked();
        let draft = &settings.game;
        let shown = state.discord_show_game;
        let look = self.cx.look;
        let sharing = self.card(Card::Games).push(
            self.switch(
                Key::ShareGame,
                shown,
                linked.then(|| crate::app::settings(Event::Game(GameEvent::Show(!shown)))),
            )
            .off((!linked).then_some(tr("Link a Discord account first.")))
            .view(look),
        );
        let user = state.discord_user.as_ref().filter(|_| linked);
        let history =
            user.is_some_and(|id| self.cx.layout.prefs.discord_activity_history.contains(id));
        let sharing = sharing.push(
            self.switch(
                Key::ActivityHistory,
                history,
                user.map(|id| game_message(GameEvent::History(id.clone(), !history))),
            )
            .off(
                user.is_none()
                    .then_some(tr("Link a Discord account first.")),
            )
            .view(look),
        );
        // The custom games, then from `never` on the programs never shown.
        let mut parts = vec![form::note(
            theme,
            tr(
                "Name a game by its executable, a file name or a full path (Browse finds one), and what to show after Playing. These come before the games Yapfast knows, but a game's Rich Presence comes first.",
            ),
        )];
        for (index, game) in self.cx.layout.prefs.game_executables.iter().enumerate() {
            let mut details = column![
                row![
                    text(game.name.as_str())
                        .size(15)
                        .color(theme.text)
                        .width(Length::Fill)
                        .wrapping(text::Wrapping::None),
                    action(
                        theme,
                        tr("Edit"),
                        Kind::Plain,
                        Some(game_message(GameEvent::Edit(index)))
                    )
                    .small(),
                    action(
                        theme,
                        tr("Remove"),
                        Kind::Plain,
                        Some(game_message(GameEvent::Remove(index)))
                    )
                    .small()
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                text(game.executable.as_str()).size(12).color(theme.muted)
            ]
            .spacing(4);
            if !game.image.is_empty() {
                details = details.push(text(game.image.as_str()).size(12).color(theme.muted));
            }
            parts.push(details.into());
        }
        parts.push(
            row![
                form::field(
                    theme,
                    "settings-game-executable",
                    tr("Executable name or full path"),
                    &draft.executable,
                )
                .on_input(|text| game_message(GameEvent::Executable(text))),
                action(
                    theme,
                    tr("Browse"),
                    Kind::Plain,
                    Some(game_message(GameEvent::Browse(GameField::Custom)))
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        );
        parts.push(
            form::field(
                theme,
                "settings-game-name",
                tr("Text after Playing (up to 128 characters)"),
                &draft.name,
            )
            .on_input(|text| game_message(GameEvent::Name(text)))
            .into(),
        );
        parts.push(
            form::field(
                theme,
                "settings-game-image",
                tr("Image key or link (optional)"),
                &draft.image,
            )
            .on_input(|text| game_message(GameEvent::Image(text)))
            .into(),
        );
        parts.push(
            form::field(
                theme,
                "settings-game-app-id",
                tr("Discord application ID (get one at https://discord.com/developers/applications)"),
                &draft.application_id,
            )
            .on_input(|text| game_message(GameEvent::ApplicationId(text)))
            .into(),
        );
        if draft.invalid {
            parts.push(form::note(
                theme,
                tr("Enter an executable and a name of up to 128 characters, without line breaks. An image needs a Discord application ID."),
            ));
        }
        let ready = !draft.executable.is_empty() && !draft.name.is_empty();
        let mut buttons = vec![
            action(
                theme,
                if draft.editing.is_some() {
                    tr("Save game")
                } else {
                    tr("Add game")
                },
                Kind::Plain,
                ready.then(|| game_message(GameEvent::Save)),
            )
            .into(),
        ];
        if draft.editing.is_some() {
            buttons.push(
                action(
                    theme,
                    tr("Cancel"),
                    Kind::Plain,
                    Some(game_message(GameEvent::Cancel)),
                )
                .into(),
            );
        }
        parts.push(form::buttons(buttons));
        let never = parts.len();
        parts.push(form::note(
            theme,
            tr("Some programs Yapfast takes for games aren't. Name one by its executable, a file name or a full path (Browse finds one), or by the name shown after Playing, and it isn't shown as the game you play."),
        ));
        for (index, entry) in self.cx.layout.prefs.blocked_games.iter().enumerate() {
            // On, it's hidden; off, it's allowed to show as a game again,
            // and stays listed to be hidden with one press.
            parts.push(
                row![
                    column![
                        text(entry.name.as_str())
                            .size(15)
                            .color(if entry.on { theme.text } else { theme.muted })
                            .wrapping(text::Wrapping::None),
                        text(if entry.on {
                            "Hidden: never shown as a game"
                        } else {
                            "Allowed: shown as a game while it runs"
                        })
                        .size(12)
                        .color(theme.muted)
                    ]
                    .spacing(2)
                    .width(Length::Fill),
                    form::toggle(
                        theme,
                        entry.on,
                        Some(game_message(GameEvent::ToggleBlocked(index)))
                    ),
                    action(
                        theme,
                        tr("Remove"),
                        Kind::Plain,
                        Some(game_message(GameEvent::Unblock(index)))
                    )
                    .small()
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .into(),
            );
        }
        parts.push(
            row![
                form::field(
                    theme,
                    "settings-game-blocked",
                    tr("Executable, full path or name shown after Playing"),
                    &draft.blocked,
                )
                .on_input(|text| game_message(GameEvent::Blocked(text))),
                action(
                    theme,
                    tr("Browse"),
                    Kind::Plain,
                    Some(game_message(GameEvent::Browse(GameField::Blocked)))
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        );
        if draft.blocked_invalid {
            parts.push(form::note(
                theme,
                tr("Enter an executable or a name, without line breaks."),
            ));
        }
        // The games found among the running programs are only found while the
        // game played is shared.
        let scanning = linked && shown;
        parts.push(form::buttons(vec![
            action(
                theme,
                tr("Choose from detected games"),
                Kind::Plain,
                scanning.then(|| game_message(GameEvent::Detected)),
            )
            .into(),
            action(
                theme,
                tr("Never show"),
                Kind::Plain,
                (!draft.blocked.trim().is_empty()).then(|| game_message(GameEvent::Block)),
            )
            .into(),
        ]));
        if !scanning {
            parts.push(form::note(
                theme,
                "Choose from detected games lists the programs Yapfast takes for games while Share the game you play is on.",
            ));
        }
        let hidden = parts.split_off(never);
        let listed = |title: &'static str, parts: Vec<Element<'a, Message>>| {
            form::section(title)
                .push(form::padded(column(parts).spacing(form::GAP)))
                .view(look)
        };
        form::sections(
            sharing
                .view(look)
                .into_iter()
                .chain(listed(tr("Custom games"), parts))
                .chain(listed(tr("Never show as a game"), hidden)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_file_is_kept_by_its_path_or_under_wine_by_its_file_name() {
        let native = Path::new("/home/me/Games/Celeste/Celeste");
        assert_eq!(
            picked_executable(native, false).as_deref(),
            Some("/home/me/Games/Celeste/Celeste")
        );
        let wine = Path::new("/home/me/.wine/drive_c/Games/Hades/Hades.EXE");
        assert_eq!(picked_executable(wine, false).as_deref(), Some("Hades.EXE"));
        let windows = Path::new("C:\\Games\\Hades\\Hades.exe");
        assert_eq!(
            picked_executable(windows, true).as_deref(),
            Some("C:\\Games\\Hades\\Hades.exe")
        );
        assert_eq!(picked_executable(Path::new("/two\nlines"), false), None);
    }

    #[test]
    fn a_chosen_file_suggests_its_name_without_the_extension() {
        assert_eq!(suggested_name("/home/me/Games/Celeste/Celeste"), "Celeste");
        assert_eq!(suggested_name("C:\\Games\\Hades\\Hades.exe"), "Hades");
        assert_eq!(suggested_name("Game.x86_64"), "Game");
        assert_eq!(suggested_name("/games/.hidden"), ".hidden");
        assert_eq!(suggested_name(&"a".repeat(200)).len(), GAME_NAME);
    }

    #[test]
    fn a_blocked_entry_is_trimmed_kept_once_and_refused_when_empty_or_broken() {
        let mut blocked = vec![];
        assert!(add_blocked(&mut blocked, "  Spotify.exe "));
        assert!(add_blocked(&mut blocked, "spotify.EXE"), "already there");
        assert_eq!(blocked.len(), 1, "kept once");
        assert_eq!(blocked[0].name, "Spotify.exe", "as first written");
        assert!(add_blocked(&mut blocked, "Visual Studio Code"));
        assert_eq!(blocked.len(), 2);
        assert!(!add_blocked(&mut blocked, "   "));
        assert!(!add_blocked(&mut blocked, "two\nlines"));
        assert!(!add_blocked(&mut blocked, &"x".repeat(4097)));
        assert_eq!(blocked.len(), 2, "refused entries add nothing");
    }

    #[test]
    fn adding_a_game_turned_off_turns_it_on_again_and_only_those_on_are_never_shown() {
        use crate::layout::active_blocked;
        let mut blocked = vec![];
        add_blocked(&mut blocked, "Roblox");
        add_blocked(&mut blocked, "Spotify");
        blocked[0].on = false;
        assert_eq!(
            active_blocked(&blocked),
            ["Spotify"],
            "an allowed game isn't left out"
        );
        assert!(add_blocked(&mut blocked, "roblox"));
        assert_eq!(blocked.len(), 2, "it stayed one entry");
        assert!(blocked[0].on, "and is hidden again");
        assert_eq!(active_blocked(&blocked), ["Roblox", "Spotify"]);
    }
}
