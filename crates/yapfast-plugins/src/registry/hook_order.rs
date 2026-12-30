//! A saved preference can change the order of eligible plugins, never membership.
//! Build the chains and legal drag ranges together when the registry changes.
use std::{collections::BTreeMap, path::Path, sync::Arc};

use anyhow::{Result, ensure};
use yapfast_plugin_api::{PluginId, hook::HookKind};

use super::Registry;

const FILE: &str = "hook-order.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookRow {
    pub id: PluginId,
    /// Inclusive positions that keep all dependencies before their dependents.
    pub first: usize,
    pub last: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookOrder {
    pub hook: HookKind,
    pub rows: Arc<[HookRow]>,
    pub custom: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookEdit {
    /// Carry the displayed order so a reload during a drag can't move a different row.
    Move {
        shown: HookOrder,
        from: usize,
        to: usize,
    },
    Reset(HookKind),
}

#[derive(Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct Preferences(BTreeMap<HookKind, Vec<PluginId>>);

impl Preferences {
    pub(super) fn load(root: &Path) -> Self {
        let file = match std::fs::File::open(root.join(FILE)) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                tracing::warn!(%error, "could not read plugin hook order");
                return Self::default();
            }
        };
        serde_json::from_reader(std::io::BufReader::new(file)).unwrap_or_else(|error| {
            tracing::warn!(%error, "invalid plugin hook order, using defaults");
            Self::default()
        })
    }

    pub(crate) fn save(&self, root: &Path) -> Result<()> {
        crate::json_file::write_with(&root.join(FILE), |file| {
            Ok(serde_json::to_writer_pretty(file, self)?)
        })
    }
}

impl Registry {
    pub(crate) fn hook_orders(&self) -> Arc<[HookOrder]> {
        Arc::clone(&self.hooks)
    }

    pub(crate) fn edited_hooks(&self, edit: HookEdit) -> Result<Option<Preferences>> {
        let mut next = self.preferences.clone();
        match edit {
            HookEdit::Reset(hook) => {
                next.0.remove(&hook);
            }
            HookEdit::Move { shown, from, to } => {
                let current = self.hooks.iter().find(|chain| chain.hook == shown.hook);
                ensure!(
                    current == Some(&shown),
                    "The plugins changed. Try moving the plugin again."
                );
                let rows = &shown.rows;
                ensure!(
                    from < rows.len() && to < rows.len(),
                    "Unknown hook position"
                );
                let row = &rows[from];
                let to = to.clamp(row.first, row.last);
                if from == to {
                    return Ok(None);
                }
                let mut ordered: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();
                let moving = ordered.remove(from);
                ordered.insert(to, moving);

                // Refill only active slots. Turning off B in [A, B, C] and moving C
                // ahead of A must bring B back between them when enabled again.
                let saved = next.0.entry(shown.hook).or_default();
                let mut active: std::collections::BTreeSet<_> =
                    rows.iter().map(|row| &row.id).collect();
                let mut replacements = ordered.into_iter();
                saved.retain_mut(|id| {
                    if active.remove(id) {
                        *id = replacements.next().expect("one slot per active plugin");
                        true
                    } else {
                        self.entries.get(id).is_some_and(|entry| !entry.runs())
                    }
                });
                saved.extend(replacements);
            }
        }
        Ok((next != self.preferences).then_some(next))
    }

    pub(crate) fn apply_hooks(&mut self, preferences: Preferences) {
        self.preferences = preferences;
        self.rebuild_hooks();
    }

    pub(super) fn rebuild_hooks(&mut self) {
        // Indices in activation order give us a topological traversal even
        // through a dependency that doesn't participate in this hook.
        let positions: BTreeMap<_, _> = self
            .order
            .iter()
            .enumerate()
            .map(|(i, id)| (id, i))
            .collect();
        let needs: Vec<Vec<usize>> = self
            .order
            .iter()
            .map(|id| {
                let manifest = &self.entries[id].manifest;
                manifest
                    .dependencies
                    .keys()
                    .chain(manifest.optional_dependencies.keys())
                    .filter_map(|id| positions.get(id).copied())
                    .collect()
            })
            .collect();

        // A broken install can leave the registry with only its id fallback.
        // Never offer a move if the graph has no valid dependency order.
        if needs
            .iter()
            .enumerate()
            .any(|(i, parents)| parents.iter().any(|&parent| parent >= i))
        {
            self.hooks = Arc::default();
            return;
        }
        self.hooks = HookKind::ALL
            .into_iter()
            .filter_map(|hook| {
                // Each matching link handler makes an independent offer.
                if hook == HookKind::LinkOpen {
                    return None;
                }
                let eligible = |id: &PluginId| {
                    let entry = &self.entries[id];
                    entry.runs() && entry.manifest.permissions.allows(hook.capability())
                };
                let mut chain: Vec<_> = self
                    .order
                    .iter()
                    .enumerate()
                    .filter_map(|(i, id)| eligible(id).then_some(i))
                    .collect();
                if chain.len() < 2 {
                    return None;
                }
                let saved = self.preferences.0.get(&hook);
                if let Some(saved) = saved {
                    // A new dependency inherits the earliest priority of any plugin
                    // needing it. Stable ties and unranked plugins use activation order.
                    let mut priority = vec![saved.len(); needs.len()];
                    for (rank, id) in saved.iter().enumerate() {
                        if let Some(&i) = positions.get(id)
                            && eligible(id)
                        {
                            priority[i] = rank;
                        }
                    }
                    for i in (0..needs.len()).rev() {
                        for &dependency in &needs[i] {
                            priority[dependency] = priority[dependency].min(priority[i]);
                        }
                    }
                    chain.sort_by_key(|&i| priority[i]);
                }
                let rows = ranges(&chain, &needs)
                    .map(|(i, first, last)| HookRow {
                        id: self.order[i].clone(),
                        first,
                        last,
                    })
                    .collect();
                Some(HookOrder {
                    hook,
                    rows,
                    custom: saved.is_some(),
                })
            })
            .collect();
    }
}

/// Pass the latest preceding hook down the graph and the earliest following
/// hook back up. Both drag and keyboard moves use the same bounds.
fn ranges<'a>(
    chain: &'a [usize],
    needs: &[Vec<usize>],
) -> impl Iterator<Item = (usize, usize, usize)> + 'a {
    let mut at = vec![None; needs.len()];
    for (rank, &i) in chain.iter().enumerate() {
        at[i] = Some(rank);
    }
    let mut first = vec![0; needs.len()];
    let mut end = vec![chain.len(); needs.len()];
    for (i, parents) in needs.iter().enumerate() {
        for &parent in parents {
            first[i] = first[i].max(at[parent].map_or(first[parent], |rank| rank + 1));
        }
    }
    for (i, parents) in needs.iter().enumerate().rev() {
        for &parent in parents {
            end[parent] = end[parent].min(at[i].unwrap_or(end[i]));
        }
    }
    chain.iter().map(move |&i| (i, first[i], end[i] - 1))
}
