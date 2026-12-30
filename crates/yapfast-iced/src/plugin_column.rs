//! A plugin's column between the server rail and the channel list
//! (`ui.set_column`, `Slot::Column`): folders open with their servers, lone
//! servers, lines and the plugin's own tiles, drawn as the rail draws its
//! own (`rail::View` with `column` set), as BetterFolders puts a folder's
//! servers in a bar of their own. A folder listed here stays closed in the
//! rail. A click does what the rail's does, and the plugin hears
//! `column_click`.

use std::collections::BTreeSet;

use yapfast_core::plugins::prefs::{ColumnKind, SideColumn};

use crate::app::App;
use crate::rail::{Kind, RailItem};

/// The column a plugin set, when one shows, with its plugin's id.
pub fn column(app: &App) -> Option<(String, &SideColumn)> {
    let (plugin, column) = app.client.state().plugin_slots.as_deref()?.column()?;
    column.shows().then(|| (plugin.id.clone(), column))
}

/// Whether the column shows.
pub fn shown(app: &App) -> bool {
    column(app).is_some()
}

/// How wide the column is: the rail's own width, as the original's bar.
pub fn width(app: &App) -> f32 {
    if shown(app) {
        crate::rail::resolved_width(
            app.themes.package_layout(&app.theme.id),
            app.themes.chrome(&app.theme.id),
        )
    } else {
        0.0
    }
}

/// The folders the column lists, which the rail draws closed.
pub fn taken_folders(app: &App) -> BTreeSet<String> {
    column(app)
        .map(|(_, column)| column.folders().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The rail's open folders less the column's: what the rail expands.
pub fn rail_folders(app: &App) -> BTreeSet<String> {
    let shown = crate::sidebar::tree::folders_shown(app);
    let taken = taken_folders(app);
    if taken.is_empty() {
        return shown.into_owned();
    }
    shown
        .iter()
        .filter(|folder| !taken.contains(*folder))
        .cloned()
        .collect()
}

/// The column's rows: each entry as the rail would draw it, with the rail's
/// own marks (unread, mentions, who is in voice), built from a rail that
/// has the column's folders open.
pub fn items(app: &App) -> Vec<RailItem> {
    let Some((_, column)) = column(app) else {
        return Vec::new();
    };
    let open: BTreeSet<String> = column.folders().map(str::to_owned).collect();
    let full = crate::rail::rail(app, &open);
    let mut items: Vec<RailItem> = Vec::new();
    for entry in &column.entries {
        match entry.kind {
            ColumnKind::Folder => {
                let Some(at) = full.iter().position(|item| {
                    item.id == entry.id && matches!(item.kind, Kind::Folder { .. })
                }) else {
                    continue;
                };
                let folder = &full[at];
                if column.folder_faces {
                    items.push(folder.clone());
                }
                let nested: Vec<RailItem> = full[at + 1..]
                    .iter()
                    .take_while(|item| matches!(item.kind, Kind::Nested { .. }))
                    .cloned()
                    .collect();
                let last = nested.len().saturating_sub(1);
                for (index, mut server) in nested.into_iter().enumerate() {
                    // Without the folder's face over them, the servers
                    // stand as the rail's own, off the folder's strip.
                    if !column.folder_faces {
                        server.kind = Kind::Server;
                    } else if let Kind::Nested { tint, .. } = server.kind {
                        server.kind = Kind::Nested {
                            tint,
                            last: index == last,
                        };
                    }
                    items.push(server);
                }
            }
            ColumnKind::Server => {
                // A Discord server as the rail names it, or a Matrix one.
                let id = format!("discord:{}", entry.id);
                if let Some(server) = full.iter().find(|item| {
                    (item.id == id || item.id == entry.id)
                        && matches!(item.kind, Kind::Server | Kind::Nested { .. })
                }) {
                    let mut server = server.clone();
                    server.kind = Kind::Server;
                    items.push(server);
                }
            }
            ColumnKind::Divider => {
                if !items.is_empty() {
                    items.push(RailItem {
                        id: format!("divider-{}", items.len()),
                        name: String::new(),
                        icon: None,
                        group_icon: None,
                        kind: Kind::Divider,
                        selected: false,
                        unread: false,
                        badge: String::new(),
                        badge_kind: Default::default(),
                        call: false,
                        media: None,
                        busy: crate::rail::Busy::default(),
                        unavailable: false,
                    });
                }
            }
            ColumnKind::Item => {
                items.push(RailItem {
                    id: format!("{}{}", ITEM, entry.id),
                    name: entry.label.clone(),
                    icon: entry
                        .icon
                        .clone()
                        .filter(|icon| icon.starts_with("https://")),
                    group_icon: None,
                    kind: Kind::Server,
                    selected: entry.selected,
                    unread: entry.unread,
                    badge: entry.badge.clone(),
                    badge_kind: Default::default(),
                    call: false,
                    media: None,
                    busy: crate::rail::Busy::default(),
                    unavailable: false,
                });
            }
        }
    }
    items
}

/// What an item's id starts with in the column's rows, so a click on one
/// is told apart from a server's.
pub const ITEM: &str = crate::rail::PLUGIN_ITEM;

/// Hands the plugin a click on its column.
pub fn tell(app: &mut App, kind: &str, id: &str) {
    let Some((plugin, _)) = column(app) else {
        return;
    };
    let id = id.strip_prefix(ITEM).unwrap_or(id);
    // A server as `servers.list` names it.
    let id = if kind == "server" {
        yapfast_plugin_api::shapes::server(id).to_owned()
    } else {
        id.to_owned()
    };
    app.client
        .dispatch(yapfast_core::application::Action::PluginInput(
            yapfast_core::plugins::Input::Column {
                plugin,
                kind: kind.to_owned(),
                id,
            },
        ));
    app.dirty = true;
}
