//! Settings → Plugins: the plugins installed (`installed`), the marketplace
//! they come from (`browse`), a plugin's own page with its settings and what
//! it can do, the same before it's installed and after (`detail`), what holds
//! for all of them (`options`), and the dialogs over them (`modals`).
//!
//! The page draws a copy of what the runtime knows
//! (`Application::plugins_page`), and what the person does goes back as a
//! `page::Request`, which the runtime answers. Nothing is guessed here: a
//! switch that was flipped shows the state the runtime settles it in, carried
//! back as an effect and synced into the next view.
//!
//! A plugin's form is kept here while its page is open (`forms` and `trees`),
//! because the widgets the form is drawn from borrow from it and a drawing
//! outlives the copy the runtime handed over.

use std::collections::{BTreeMap, BTreeSet};
#[cfg(feature = "plugins")]
use std::sync::Arc;

#[cfg(not(feature = "plugins"))]
use iced::Element;
#[cfg(feature = "plugins")]
use iced::{
    Alignment, Color, Element, Length, Task,
    widget::{Space, button, column, container, row, scrollable, text},
};
#[cfg(feature = "plugins")]
use yapfast_core::plugins::marketplace::icon_url;
#[cfg(feature = "plugins")]
use yapfast_core::plugins::page::{
    self, Advanced, Catalog, Find, Helper, Installed, Listing, Origin, Permission, Progress, Reach,
    Request, Tone,
};
#[cfg(feature = "plugins")]
use yapfast_core::plugins::settings::{
    self, Edit, Form, Input, Kind as SettingKind, Refused, Value, address,
};
#[cfg(feature = "plugins")]
use yapfast_iced_kit::theme_page as theme_kit;

#[cfg(feature = "plugins")]
mod browse;
#[cfg(feature = "plugins")]
mod detail;
#[cfg(feature = "plugins")]
mod hook_order;
#[cfg(feature = "plugins")]
mod installed;
#[cfg(feature = "plugins")]
mod modals;
#[cfg(feature = "plugins")]
mod options;

#[cfg(feature = "plugins")]
use super::Event;
use super::{Page, Settings};
use crate::app::Message;
use crate::ctx::Cx;
use crate::form;
#[cfg(feature = "plugins")]
use crate::{
    controls::{self, Kind as ActionKind},
    fonts::BOLD,
    pictures::Icon,
    plugin_tree,
    theme::Theme,
};

#[cfg(feature = "plugins")]
use browse::matching_listings;
#[cfg(feature = "plugins")]
mod search;
#[cfg(feature = "plugins")]
pub use search::{found_settings, result_row as found_row, reveal};

#[cfg(feature = "plugins")]
mod bring;
#[cfg(feature = "plugins")]
pub use bring::{BringEvent, BringPage};
#[cfg(feature = "plugins")]
pub(in crate::settings) use modals::URL_FIELD;

/// Which part of the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Installed,
    Browse,
    Options,
    /// Bringing plugins over from another client, which Add plugin opens: a
    /// screen with a way back rather than a tab of its own.
    FromClient,
}

/// The devtools' views of one plugin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DevTab {
    /// Its log, as it comes.
    #[default]
    Console,
    /// What each slot shows of it.
    Slots,
    /// The host calls it made and what it was handed, with timing and size.
    Calls,
}

/// What the page keeps while Settings is open. A build without the plugin
/// system keeps it for the field in `Settings` and draws none of it.
#[derive(Default)]
#[cfg_attr(
    not(feature = "plugins"),
    allow(
        dead_code,
        reason = "a build without the plugin system draws no plugin page"
    )
)]
pub struct PluginPage {
    pub tab: Tab,
    /// The marketplace's search field, which it filters by.
    pub search: String,
    /// What the Installed tab's search field holds, which filters the
    /// installed plugins by name, description and id as it's typed.
    pub installed_search: String,
    /// The marketplace's category chosen, in lowercase; none shows them all.
    pub category: Option<String>,
    /// Every category shows, rather than those with the most plugins.
    pub all_categories: bool,
    /// The dialog that installs from a link is open, and the link typed.
    pub adding_link: bool,
    pub url: String,
    /// The plugin whose page is open, by id, installed or not.
    pub open: Option<String>,
    /// How far the list was scrolled when that page was opened from it, which
    /// going back returns to.
    pub left_at: f32,
    /// The folded parts of the page that were opened, or of those that start
    /// open, closed.
    pub folds: BTreeSet<&'static str>,
    /// Which dropdown is open, by what it sets.
    pub dropdown: Option<String>,
    /// Keep the selected action even when the order of the lists changes.
    #[cfg(feature = "plugins")]
    selected_hook: Option<yapfast_plugin_api::hook::HookKind>,
    /// Options' Sandbox check shows what the helper reported.
    pub sandbox_check: bool,
    /// Multi-line editors and incomplete colour codes, by setting key.
    pub drafts: BTreeMap<String, String>,
    /// What the person is typing in one single-line field.
    #[cfg(feature = "plugins")]
    typing: Option<Typing>,
    /// The editors of the open plugin's multi-line settings, by key, made
    /// when its form is read so the view only borrows them.
    #[cfg(feature = "plugins")]
    pub areas: BTreeMap<String, crate::field::Draft>,
    /// What the window keeps of the plugin's drawings on its page (a widget
    /// setting's, its own settings page): typed text, open tabs.
    #[cfg(feature = "plugins")]
    pub local: crate::plugin_tree::Local,
    /// The open plugin's form, and the trees its widget settings draw. They
    /// are kept here so a drawing can borrow them.
    #[cfg(feature = "plugins")]
    pub form: Option<Form>,
    #[cfg(feature = "plugins")]
    pub trees: BTreeMap<String, Arc<yapfast_core::plugins::ui::Tree>>,
    /// The plugin whose Uninstall was pressed, while the page asks whether to
    /// keep its data.
    pub uninstalling: Option<String>,
    /// Why the last sound the person picked for a plugin wasn't taken.
    pub sound_problem: Option<String>,
    /// Reset to defaults was pressed, and the page asks first.
    pub resetting: bool,
    /// Which of the devtools' views shows on a plugin's page.
    pub dev_tab: DevTab,
    /// The marketplace's (or Installed's) pick mode is on: each row has a
    /// box, and a bar at the foot says what to do with the ticked ones.
    pub selecting: bool,
    /// The plugins ticked, by id.
    pub picked: BTreeSet<String>,
    /// The one ticked last, which a click with Shift held ticks the range
    /// from.
    pub last_picked: Option<String>,
    /// The review of everything ticked is open, before Install all.
    pub bulk_review: bool,
    /// The installs a review starts leave the plugins off (turned on after
    /// installing unless ticked here).
    pub bulk_leave_off: bool,
    /// Uninstalling the ticked plugins is asked first.
    pub bulk_uninstalling: bool,
    /// From another client's tab, while it is open.
    #[cfg(feature = "plugins")]
    pub bring: BringPage,
    /// The red install dialog's box, ticked: a plugin asking for a powerful
    /// permission installs only once the person said they understand.
    pub powerful_confirmed: bool,
    /// The setting Settings' search opened the page at, by key: marked
    /// until another page opens.
    pub found: Option<String>,
    /// What the runtime last said the page shows, and when: drawing reads it
    /// rather than asking the runtime each frame. It is forgotten when a
    /// plugin's status or the page's own state moves, and after a second, so
    /// the helper's memory still updates while the page is open.
    #[cfg(feature = "plugins")]
    view: std::cell::RefCell<Option<(std::time::Instant, Arc<page::View>)>>,
}

#[cfg(feature = "plugins")]
struct Typing {
    at: String,
    text: String,
    /// Cleared once the page's tick has saved this edit.
    changed: Option<std::time::Instant>,
}

#[cfg(feature = "plugins")]
impl PluginPage {
    /// Use the page's existing tick to coalesce keystrokes. Finish the edit
    /// before another control changes the form, especially a move or removal
    /// that would give the field's address to a different row.
    fn finish_typing(&mut self, event: &PluginEvent) -> Option<Edit> {
        let typing = self.typing.as_mut()?;
        match event {
            PluginEvent::Draft { at, .. } if *at == typing.at => return None,
            PluginEvent::Tick => {
                if typing.changed?.elapsed() < std::time::Duration::from_millis(300) {
                    return None;
                }
                // Keep the text under the caret. For instance, saving "1."
                // as a number must leave the dot for the next digit.
                typing.changed = None;
                return submit_edit(&typing.at, typing.text.clone());
            }
            _ => {}
        }
        let typing = self.typing.take()?;
        typing.changed?;
        submit_edit(&typing.at, typing.text)
    }

    /// How long a drawn copy of the page is kept with nothing moving.
    const KEPT: std::time::Duration = std::time::Duration::from_secs(1);

    /// What the page shows, from the copy kept since the last change.
    pub fn view(&self, app: &yapfast_core::application::Application) -> Arc<page::View> {
        let mut kept = self.view.borrow_mut();
        if let Some((at, view)) = kept.as_ref()
            && at.elapsed() < Self::KEPT
        {
            return Arc::clone(view);
        }
        let view = Arc::new(app.plugins_page());
        *kept = Some((std::time::Instant::now(), Arc::clone(&view)));
        view
    }

    /// Drops the kept copy, so the next draw asks the runtime again.
    pub fn forget(&self) {
        self.view.borrow_mut().take();
    }

    /// Leaves pick mode, with nothing ticked and no question about the ticked
    /// ones open.
    pub fn leave_picking(&mut self) {
        self.selecting = false;
        self.picked.clear();
        self.last_picked = None;
        self.bulk_review = false;
        self.bulk_uninstalling = false;
    }

    /// Whether one of the page's own dialogs is open: Escape closes it first.
    pub fn asking(&self, app: &yapfast_core::application::Application) -> bool {
        self.bulk_review
            || self.bulk_uninstalling
            || self.adding_link
            || self.uninstalling.is_some()
            || matches!(app.plugin_page.find, Find::Review(_))
            || app.plugin_page.bulk.is_some()
    }
}

impl std::fmt::Debug for PluginPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginPage")
            .field("tab", &self.tab)
            .field("open", &self.open)
            .finish_non_exhaustive()
    }
}

/// What the page sends.
#[derive(Clone, Debug)]
pub enum PluginEvent {
    /// The switch in Options that lets plugins use powerful permissions.
    SetPowerful(bool),
    /// The red install dialog's "I understand" box.
    ConfirmPowerful(bool),
    /// Copies a plugin's local endpoint token.
    CopyToken(String),
    /// Shows or hides what the plugin helper reported of its sandbox, in
    /// Options.
    ToggleSandboxCheck,
    /// Copies that report, to send to whoever asked for it.
    CopySandboxCheck(String),
    /// Opens the file picker for one of the sounds a plugin replaces.
    PickSound {
        id: String,
        event: String,
    },
    /// The person's own file for a plugin's replaced sound, or none to go
    /// back to the plugin's own.
    SetSound {
        id: String,
        event: String,
        file: Option<std::path::PathBuf>,
    },
    /// Runs a plugin or stops it.
    SetEnabled {
        id: String,
        enabled: bool,
    },
    /// The page opened or closed, so the runtime samples the helper's memory
    /// while it's up and drops the catalog when it isn't.
    Opened(bool),
    Tab(Tab),
    Search(String),
    /// The Installed tab's search field took a keystroke, or was cleared.
    SearchInstalled(String),
    /// What Installed searched for, searched for in the marketplace.
    SearchAll,
    /// The marketplace's category, in lowercase; none for all of them.
    Category(Option<String>),
    /// Shows every category, or only those with the most plugins.
    AllCategories(bool),
    /// Lets go of the marketplace's search and category.
    ClearBrowse,
    /// The marketplace's order.
    SortMarket(MarketSort),
    /// Reads the marketplace again after it couldn't be.
    Retry,
    /// Opens or closes the dialog that installs from a link.
    AddLink(bool),
    Url(String),
    /// A plugin in a list was pressed: its page opens once how far the list
    /// is scrolled is read ([`PluginEvent::OpenFrom`]).
    Show(String),
    OpenFrom {
        id: String,
        left_at: f32,
    },
    /// Opens a plugin's page, installed or not.
    Open(String),
    /// Opens or closes a folded part of the page, by its name.
    Fold(&'static str),
    /// Opens the page that shows a plugin's source, in the browser.
    OpenCode(String),
    /// Copies what a bug report about a plugin needs.
    CopyReport(String),
    /// Leaves it, for the list.
    Back,
    /// Opens or closes a dropdown, by what it sets.
    Dropdown(Option<String>),
    /// A single-line field saves as the person types.
    Draft {
        at: String,
        text: String,
    },
    /// Enter saves a single-line field immediately.
    Submit,
    /// Multi-line settings have their own Save button.
    Multiline {
        key: String,
        text: String,
    },
    Save(String),
    /// A colour setting's code was typed: kept as typed, and the setting's
    /// value once it's a whole code (or empty, which is none).
    Colour {
        key: String,
        text: String,
    },
    /// A switch, a select or a slider settled on a value.
    Set {
        key: String,
        value: String,
    },
    /// A list's row field settled on a value.
    SetField {
        key: String,
        row: usize,
        field: String,
        value: String,
    },
    AddRow(String),
    RemoveRow {
        key: String,
        row: usize,
    },
    MoveRow {
        key: String,
        row: usize,
        to: i32,
    },
    ResetSettings,
    /// A cell of a plugin's drawing on its page was used: a widget
    /// setting's, by its key, or its own settings page's, with none.
    #[cfg(feature = "plugins")]
    Act {
        key: Option<String>,
        act: crate::plugin_tree::Act,
    },
    /// Starts a plugin again: after it ran out of memory, or the devtools'
    /// Reload.
    Restart(String),
    /// Turns the devtools on or off (Options).
    SetDevtools(bool),
    /// A second passed while the devtools show: the page is read again.
    Tick,
    DevTab(DevTab),
    /// Applies a plugin's changes to Yapfast's own interface, or not.
    SetLooks {
        id: String,
        on: bool,
    },
    /// Reset to defaults pressed (`true`), or its question answered No.
    AskReset(bool),
    /// Install on a card: the review comes first.
    Install(String),
    /// Install on the plugin's own page, which says what it can do beside it.
    InstallRead(String),
    Find,
    Confirm,
    Cancel,
    /// Stores what Install said yes to: sent a moment after it, so the row
    /// says Installing before the write holds the window.
    Write,
    /// The marketplace's or Installed's pick mode, on or off.
    Select(bool),
    /// A box ticked or unticked; with Shift held it ticks the range from
    /// the last one.
    Pick(String),
    /// Ticks every plugin the list shows now.
    PickShown,
    /// Unticks them all.
    ClearPicks,
    /// Opens or closes the review of what is ticked.
    BulkReview(bool),
    /// The review's "Turn them on after installing" box.
    BulkTurnOn(bool),
    /// Install all, from the review of what is ticked.
    BulkInstall,
    /// Stops what the run has not started, or dismisses its summary.
    EndBulk,
    /// Turns the ticked installed plugins on or off.
    BulkSet(bool),
    /// Updates the ticked installed plugins.
    BulkUpdate,
    /// Asks, or stops asking, before uninstalling the ticked ones.
    AskBulkUninstall(bool),
    /// Uninstalls them, with their data when asked.
    BulkUninstall {
        delete_data: bool,
    },
    /// Options' switch for installing what asks for nothing risky without a
    /// review.
    SetSkipReview(bool),
    /// Options' switch for turning a plugin on once it is installed.
    SetTurnOnInstalled(bool),
    /// Opens the system picker for a plugin's `.js` file.
    ChooseScript,
    /// Opens the system picker for a local plugin repository.
    ChooseFolder,
    InstallScript(std::path::PathBuf),
    LoadFolder(std::path::PathBuf),
    Uninstall {
        id: String,
        delete_data: bool,
    },
    /// Uninstall was pressed on a plugin's page: the page asks whether to keep
    /// its data; `None` cancels.
    AskUninstall(Option<String>),
    Update(String),
    /// Updates every plugin that has an update and asks for nothing new.
    UpdateAll,
    RollBack(String),
    #[cfg(feature = "plugins")]
    Revoke {
        id: String,
        permission: Permission,
    },
    #[cfg(feature = "plugins")]
    SelectHook(yapfast_plugin_api::hook::HookKind),
    #[cfg(feature = "plugins")]
    EditHook(yapfast_core::plugins::registry::HookEdit),
    SetMemoryBudget(u32),
    SetIdleMinutes(u32),
    /// The Installed tab's order, as `layout.json` keeps it.
    SortInstalled(Sort),
    /// Turns a plugin on or off in one place: a server's id, or `dms`.
    SetPlaceOn {
        id: String,
        place: String,
        on: bool,
    },
    /// What a plugin does in servers its page doesn't list: off with
    /// `only`.
    SetScopeOnly {
        id: String,
        only: bool,
    },
    /// What marks a plugin heavy: a share of one core in percent, a memory in
    /// MiB; `u32::MAX` never.
    SetHeavyCpu(u32),
    SetHeavyMemory(u32),
    /// The corner's warning when a plugin nears Discord's rate limits.
    SetRateWarnings(bool),
    SetCredits(bool),
    SetMenuRows(u32),
    Unpin(String),
    /// Where plugins' toasts stack, their order, how many show and for how
    /// long.
    #[cfg(feature = "plugins")]
    SetToasts(crate::plugin_toasts::Setting),
    /// Safe mode: every plugin off, remembering which were on.
    TurnAllOff,
    /// Safe mode: exactly the remembered set back on.
    TurnBackOn,
    /// Opens a plugin's page at one of its settings, which Settings' search
    /// found: the page scrolls to it and marks it.
    OpenSetting {
        id: String,
        key: String,
    },
    /// What happened on From another client's screen.
    #[cfg(feature = "plugins")]
    Bring(BringEvent),
}

/// The orders the Installed tab lists plugins in, within its on and off
/// groups.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Name,
    /// The most processor time in the last ten seconds first.
    CpuNow,
    Memory,
    /// The most processor time since Yapfast started first.
    CpuTotal,
}

#[cfg(feature = "plugins")]
impl Sort {
    const ALL: [Sort; 4] = [Sort::Name, Sort::CpuNow, Sort::Memory, Sort::CpuTotal];

    /// What `layout.json` keeps.
    fn key(self) -> &'static str {
        match self {
            Sort::Name => "name",
            Sort::CpuNow => "cpu",
            Sort::Memory => "memory",
            Sort::CpuTotal => "total",
        }
    }

    fn of(key: &str) -> Sort {
        Sort::ALL
            .into_iter()
            .find(|sort| sort.key() == key)
            .unwrap_or_default()
    }

    fn label(self) -> &'static str {
        match self {
            Sort::Name => "Sort by name",
            Sort::CpuNow => "Sort by processor, last 10 s",
            Sort::Memory => "Sort by memory",
            Sort::CpuTotal => "Sort by processor, since start",
        }
    }
}

/// The orders the marketplace lists plugins in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarketSort {
    #[default]
    Name,
    /// The fewest permissions first.
    Reach,
}

#[cfg(feature = "plugins")]
impl MarketSort {
    const ALL: [MarketSort; 2] = [MarketSort::Name, MarketSort::Reach];

    /// What `layout.json` keeps.
    fn key(self) -> &'static str {
        match self {
            MarketSort::Name => "name",
            MarketSort::Reach => "reach",
        }
    }

    fn of(key: &str) -> MarketSort {
        MarketSort::ALL
            .into_iter()
            .find(|sort| sort.key() == key)
            .unwrap_or_default()
    }

    fn label(self) -> &'static str {
        match self {
            MarketSort::Name => "Name",
            MarketSort::Reach => "Fewest permissions",
        }
    }
}

/// The steps a plugin's heavy marks are chosen from: a share of one core over
/// the last ten seconds, in percent, and a memory, in MiB. `u32::MAX` is never.
#[cfg(feature = "plugins")]
const HEAVY_CPU: [u32; 7] = [1, 2, 5, 10, 25, 50, u32::MAX];
#[cfg(feature = "plugins")]
const HEAVY_MEMORY: [u32; 7] = [8, 16, 32, 64, 128, 256, u32::MAX];
/// What marks a plugin heavy until the person picks: 5% of a core, 64 MiB.
#[cfg(feature = "plugins")]
const HEAVY_CPU_DEFAULT: u32 = 5;
#[cfg(feature = "plugins")]
const HEAVY_MEMORY_DEFAULT: u32 = 64;

/// Why a plugin is heavy, if it is: what it took over the thresholds.
#[cfg(feature = "plugins")]
fn heavy(usage: &page::Usage, cpu_percent: u32, memory_mib: u32) -> Option<String> {
    let mut why = Vec::new();
    if cpu_percent != u32::MAX && usage.recent_percent() > f64::from(cpu_percent) {
        why.push(format!(
            "{} of a processor core over the last 10 s",
            percent(usage.recent_percent())
        ));
    }
    if memory_mib != u32::MAX
        && usage
            .memory
            .is_some_and(|bytes| bytes > u64::from(memory_mib) << 20)
    {
        why.push(format!(
            "{} of memory",
            page::bytes(usage.memory.unwrap_or_default())
        ));
    }
    (!why.is_empty()).then(|| why.join(" and "))
}

/// A share of a processor core, as `0.4%`, `12%`.
#[cfg(feature = "plugins")]
fn percent(value: f64) -> String {
    if value > 0.0 && value < 0.1 {
        "under 0.1%".to_owned()
    } else if value < 10.0 {
        format!("{value:.1}%")
    } else {
        format!("{value:.0}%")
    }
}

/// An amount of processor time, as `38 ms`, `4.2 s`, `3 min 5 s`.
#[cfg(feature = "plugins")]
fn processor(time: std::time::Duration) -> String {
    let ms = time.as_millis();
    if ms < 1_000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", time.as_secs_f64())
    } else {
        let secs = time.as_secs();
        format!("{} min {} s", secs / 60, secs % 60)
    }
}

/// A count with thousands marked, as `9,812`.
#[cfg(feature = "plugins")]
fn count(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// The search fields of Installed and Browse, which Ctrl+F focuses.
#[cfg(feature = "plugins")]
const INSTALLED_SEARCH: &str = "plugin-installed-search";
#[cfg(feature = "plugins")]
const MARKET_SEARCH: &str = "plugin-market-search";

/// Whether an installed plugin is one `query` finds: in its name, its
/// description or its id, ignoring case and the spaces round it.
#[cfg(feature = "plugins")]
fn installed_matches(plugin: &Installed, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || [&plugin.name, &plugin.description, &plugin.id]
            .into_iter()
            .any(|text| text.to_lowercase().contains(&query))
}

/// The icons the page shows now: the open plugin's, the installed ones' or
/// the marketplace's, only those the search and the category leave, so
/// narrowing a list lets go of the rest's.
#[cfg(feature = "plugins")]
pub fn page_pictures(app: &crate::app::App) -> Vec<String> {
    let Some(settings) = app.win.settings.get() else {
        return Vec::new();
    };
    if settings.section() != crate::settings::Section::Plugins {
        return Vec::new();
    }
    let page = &settings.plugins;
    let view = page.view(&app.client.app);
    let listings = listings(&view);
    if let Some(open) = &page.open {
        let has = view
            .plugin(open)
            .is_some_and(|plugin| plugin.icon.is_some())
            || listings
                .iter()
                .any(|listing| listing.id == *open && listing.icon.is_some());
        return has.then(|| icon_url(open)).into_iter().collect();
    }
    match page.tab {
        Tab::Installed => view
            .installed
            .iter()
            .filter(|plugin| installed_matches(plugin, &page.installed_search))
            .filter(|plugin| {
                plugin.icon.is_some()
                    || listings
                        .iter()
                        .any(|listing| listing.id == plugin.id && listing.icon.is_some())
            })
            .map(|plugin| icon_url(&plugin.id))
            .collect(),
        Tab::Browse => matching_listings(
            listings,
            page.category.as_deref(),
            &page.search,
            MarketSort::Name,
        )
        .into_iter()
        .filter_map(|listing| listing.icon.clone())
        .collect(),
        Tab::Options | Tab::FromClient => Vec::new(),
    }
}

/// The marketplace's listings, none until they're read.
#[cfg(feature = "plugins")]
fn listings(view: &page::View) -> &[Listing] {
    match &view.catalog {
        Catalog::Ready(listings) => listings,
        _ => &[],
    }
}

/// The search field Ctrl+F belongs to while Settings is open on Plugins:
/// Installed's or Browse's, with no plugin's own page open.
#[cfg(feature = "plugins")]
pub fn search_field(settings: &Settings) -> Option<&'static str> {
    if settings.section() != crate::settings::Section::Plugins || settings.plugins.open.is_some() {
        return None;
    }
    match settings.plugins.tab {
        Tab::Installed => Some(INSTALLED_SEARCH),
        Tab::Browse => Some(MARKET_SEARCH),
        Tab::Options | Tab::FromClient => None,
    }
}

#[cfg(feature = "plugins")]
fn plugin_message(event: PluginEvent) -> Message {
    crate::app::settings(Event::Plugin(event))
}

/// The system pickers Add plugin opens. Their answers come back as ordinary
/// plugin events, so choosing and cancelling need no state in the page.
#[cfg(feature = "plugins")]
pub(in crate::settings) fn plugin_dialog(event: &PluginEvent) -> Option<Task<Message>> {
    match event {
        PluginEvent::ChooseScript => Some(Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Install a plugin")
                    .add_filter("JavaScript plugins", &["js"])
                    .pick_file()
                    .await
                    .map(|file| file.path().to_owned())
            },
            |path| match path {
                Some(path) => plugin_message(PluginEvent::InstallScript(path)),
                None => Message::Nothing,
            },
        )),
        PluginEvent::ChooseFolder => Some(Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Choose a local plugin repository")
                    .pick_folder()
                    .await
                    .map(|folder| folder.path().to_owned())
            },
            |path| match path {
                Some(path) => plugin_message(PluginEvent::LoadFolder(path)),
                None => Message::Nothing,
            },
        )),
        PluginEvent::Bring(BringEvent::ChooseFolder) => Some(Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Choose another client's folder")
                    .pick_folder()
                    .await
                    .map(|folder| folder.path().to_owned())
            },
            |path| match path {
                Some(path) => plugin_message(PluginEvent::Bring(BringEvent::Folder(path))),
                None => Message::Nothing,
            },
        )),
        PluginEvent::CopyToken(token) => Some(iced::clipboard::write(token.clone())),
        PluginEvent::CopySandboxCheck(report) => Some(iced::clipboard::write(report.clone())),
        PluginEvent::PickSound { id, event } => {
            let (id, event) = (id.clone(), event.clone());
            let title = format!("Choose the sound for {}", sound_label(&event));
            Some(Task::perform(
                async move {
                    rfd::AsyncFileDialog::new()
                        .set_title(title)
                        .add_filter("Sounds", &["wav", "ogg", "opus", "mp3"])
                        .pick_file()
                        .await
                        .map(|file| file.path().to_owned())
                },
                move |path| match path {
                    Some(path) => plugin_message(PluginEvent::SetSound {
                        id: id.clone(),
                        event,
                        file: Some(path),
                    }),
                    None => Message::Nothing,
                },
            ))
        }
        _ => None,
    }
}

impl Settings {
    #[cfg_attr(
        not(feature = "plugins"),
        allow(
            unused_variables,
            clippy::needless_pass_by_ref_mut,
            reason = "a build without the plugin system has nothing to ask, and no page to keep"
        )
    )]
    pub(in crate::settings) fn plugin(&mut self, event: PluginEvent, cx: &mut Cx<'_>) {
        #[cfg(not(feature = "plugins"))]
        {
            let _ = (event, cx);
        }
        #[cfg(feature = "plugins")]
        {
            // A choice made from a menu or a dropdown closes it, whatever it
            // was: only the page's own clock leaves one open.
            if !matches!(event, PluginEvent::Tick | PluginEvent::Dropdown(_)) {
                self.plugins.dropdown = None;
            }
            let edit = self.plugins.finish_typing(&event);
            let saved = edit.is_some();
            let selected = self.plugins.open.as_deref();
            self.edit(cx, selected, edit);
            match event {
                PluginEvent::SetEnabled { id, enabled } => {
                    cx.plugin_request(Request::SetEnabled {
                        plugin: id,
                        enabled,
                    });
                }
                PluginEvent::Opened(open) => {
                    cx.plugin_request(if open { Request::Open } else { Request::Close });
                    if open {
                        cx.plugin_request(Request::SkipReview(cx.layout.plugin_skip_review));
                        cx.plugin_request(Request::TurnOnInstalled(
                            cx.layout.plugin_turn_on_installed.unwrap_or(true),
                        ));
                    } else {
                        self.plugins.leave_picking();
                        self.plugins.adding_link = false;
                        self.plugins.uninstalling = None;
                    }
                }
                PluginEvent::Tab(tab) => {
                    self.plugins.leave_picking();
                    // Leaving the tab forgets what it read from other
                    // clients, unless plugins are still coming over.
                    if self.plugins.tab == Tab::FromClient
                        && tab != Tab::FromClient
                        && !matches!(
                            self.plugins.view(&cx.client.app).bring.run,
                            page::BringRun::Working { .. }
                        )
                    {
                        self.plugins.bring = BringPage::default();
                        cx.plugin_request(Request::ForgetClients);
                    }
                    self.plugins.tab = tab;
                    // The runtime reads it once however often it's asked, and
                    // again when the last read failed. Bringing plugins over
                    // needs it to match them.
                    if matches!(tab, Tab::Browse | Tab::FromClient) {
                        cx.plugin_request(Request::LoadCatalog);
                    }
                }
                PluginEvent::Search(text) => self.plugins.search = text,
                PluginEvent::SearchInstalled(text) => self.plugins.installed_search = text,
                PluginEvent::SearchAll => {
                    self.plugins.search = std::mem::take(&mut self.plugins.installed_search);
                    self.plugins.category = None;
                    return self.plugin(PluginEvent::Tab(Tab::Browse), cx);
                }
                PluginEvent::Category(category) => self.plugins.category = category,
                PluginEvent::AllCategories(all) => self.plugins.all_categories = all,
                PluginEvent::ClearBrowse => {
                    self.plugins.search.clear();
                    self.plugins.category = None;
                }
                PluginEvent::SortMarket(sort) => {
                    sort.key().clone_into(&mut cx.layout.plugin_market_sort);
                    cx.keep("plugin_market_sort", sort.key());
                }
                PluginEvent::Retry => cx.plugin_request(Request::LoadCatalog),
                PluginEvent::AddLink(open) => {
                    self.plugins.adding_link = open;
                    // What the last link came to goes with the dialog, and a
                    // fetch on its way stops.
                    if matches!(
                        cx.client.app.plugin_page.find,
                        Find::Fetching { .. } | Find::Failed { .. }
                    ) {
                        cx.plugin_request(Request::Cancel);
                    }
                }
                PluginEvent::Url(text) => self.plugins.url = text,
                // `Settings::update` reads the scroll, opens a page and copies.
                PluginEvent::Show(_) | PluginEvent::OpenCode(_) | PluginEvent::CopyReport(_) => {}
                PluginEvent::OpenFrom { id, left_at } => {
                    self.plugin(PluginEvent::Open(id), cx);
                    self.plugins.left_at = left_at;
                    return;
                }
                PluginEvent::Open(id) => {
                    self.leave_plugin();
                    self.plugins.leave_picking();
                    self.wake_page(&id, cx);
                    self.plugins.open = Some(id);
                    self.plugins.left_at = 0.0;
                }
                PluginEvent::Fold(part) => {
                    if !self.plugins.folds.remove(part) {
                        self.plugins.folds.insert(part);
                    }
                }
                PluginEvent::Back => self.leave_plugin(),
                PluginEvent::Dropdown(which) => self.plugins.dropdown = which,
                PluginEvent::Draft { at, text } => {
                    self.plugins.typing = Some(Typing {
                        at,
                        text,
                        changed: Some(std::time::Instant::now()),
                    });
                    if !saved {
                        // Only the draft changed. Don't read the installed
                        // plugins and their manifests again for every key.
                        return;
                    }
                }
                PluginEvent::Submit => {}
                PluginEvent::Multiline { key, text } => {
                    self.plugins.drafts.insert(key, text);
                }
                PluginEvent::Colour { key, text } => {
                    let whole = text.is_empty() || settings::colour_code(text.trim());
                    self.plugins.drafts.insert(key.clone(), text.clone());
                    if whole {
                        self.edit(
                            cx,
                            selected,
                            Some(Edit::Set {
                                key,
                                value: Input::Text(text),
                            }),
                        );
                    }
                }
                PluginEvent::Save(key) => {
                    if let Some(text) = self.plugins.drafts.remove(&key) {
                        self.edit(cx, selected, submit_edit(&key, text));
                    }
                }
                PluginEvent::Set { key, value } => {
                    if let Some(kind) = self.kind_of(&key) {
                        let input = input_of(&kind, &value);
                        self.plugins.drafts.remove(&key);
                        self.edit(cx, selected, Some(Edit::Set { key, value: input }));
                    }
                }
                PluginEvent::SetField {
                    key,
                    row,
                    field,
                    value,
                } => {
                    if let Some(kind) = self.field_kind_of(&key, &field) {
                        let input = input_of(&kind, &value);
                        self.edit(
                            cx,
                            selected,
                            Some(Edit::SetField {
                                key,
                                row,
                                field,
                                value: input,
                            }),
                        );
                    }
                }
                PluginEvent::AddRow(key) => {
                    self.edit(cx, selected, Some(Edit::AddRow { key }));
                }
                PluginEvent::RemoveRow { key, row } => {
                    self.edit(cx, selected, Some(Edit::RemoveRow { key, row }));
                }
                PluginEvent::MoveRow { key, row, to } => {
                    if to >= 0 {
                        self.edit(
                            cx,
                            selected,
                            Some(Edit::MoveRow {
                                key,
                                row,
                                to: to as usize,
                            }),
                        );
                    }
                }
                PluginEvent::ResetSettings => {
                    self.plugins.drafts.clear();
                    self.plugins.local.drafts.clear();
                    self.plugins.resetting = false;
                    self.edit(cx, selected, Some(Edit::Reset));
                }
                PluginEvent::AskReset(asking) => self.plugins.resetting = asking,
                PluginEvent::Restart(id) => cx.plugin_request(Request::Restart { plugin: id }),
                PluginEvent::SetDevtools(on) => {
                    cx.layout.plugin_devtools = on;
                    cx.keep("plugin_devtools", on);
                    yapfast_core::plugins::devtools::set_on(on);
                }
                PluginEvent::DevTab(tab) => self.plugins.dev_tab = tab,
                PluginEvent::Tick => cx.touch(),
                PluginEvent::SetLooks { id, on } => {
                    if on {
                        cx.layout.plugin_looks_off.remove(&id);
                    } else {
                        cx.layout.plugin_looks_off.insert(id);
                    }
                    cx.keep("plugin_looks_off", &cx.layout.plugin_looks_off);
                    cx.request(crate::ctx::Request::RefreshPlugins);
                }
                PluginEvent::Act { key, act } => {
                    self.plugin_act(cx, self.plugins.open.clone(), key, act);
                }
                PluginEvent::Install(plugin) => cx.plugin_request(Request::Install { plugin }),
                PluginEvent::InstallRead(plugin) => {
                    cx.plugin_request(Request::InstallRead { plugin });
                }
                PluginEvent::Find => {
                    let url = self.plugins.url.trim().to_owned();
                    if !url.is_empty() {
                        cx.plugin_request(Request::Find { url });
                    }
                }
                PluginEvent::Confirm => {
                    // The row says Installing at once, wherever the page is
                    // scrolled to and whichever tab is open: nothing here moves
                    // the person. The write follows as `Write`.
                    self.plugins.powerful_confirmed = false;
                    cx.plugin_request(Request::Confirm);
                }
                PluginEvent::Write => {
                    cx.plugin_request(Request::Write);
                    if self.plugins.adding_link
                        && matches!(cx.client.app.plugin_page.find, Find::Idle)
                    {
                        self.plugins.adding_link = false;
                        self.plugins.url.clear();
                    }
                }
                PluginEvent::Select(on) => {
                    self.plugins.leave_picking();
                    self.plugins.selecting = on;
                }
                PluginEvent::Pick(id) => self.pick(&id, cx),
                PluginEvent::PickShown => {
                    let shown = self.shown_ids(cx);
                    self.plugins.last_picked = shown.last().cloned();
                    self.plugins.picked.extend(shown);
                }
                PluginEvent::ClearPicks => {
                    self.plugins.picked.clear();
                    self.plugins.last_picked = None;
                }
                PluginEvent::BulkReview(open) => {
                    self.plugins.bulk_review = open && !self.plugins.picked.is_empty();
                    self.plugins.bulk_leave_off = cx.layout.plugin_turn_on_installed == Some(false);
                    self.plugins.powerful_confirmed = false;
                }
                PluginEvent::BulkTurnOn(on) => self.plugins.bulk_leave_off = !on,
                PluginEvent::BulkInstall => {
                    // In the order the list shows them, which is the order they
                    // go in.
                    let ids: Vec<String> = self
                        .shown_ids(cx)
                        .into_iter()
                        .filter(|id| self.plugins.picked.contains(id))
                        .collect();
                    if !ids.is_empty() {
                        cx.plugin_request(Request::InstallMany {
                            plugins: ids,
                            turn_on: !self.plugins.bulk_leave_off,
                        });
                    }
                    self.plugins.powerful_confirmed = false;
                    self.plugins.leave_picking();
                }
                PluginEvent::EndBulk => cx.plugin_request(Request::EndBulk),
                PluginEvent::BulkSet(enabled) => {
                    for id in std::mem::take(&mut self.plugins.picked) {
                        cx.plugin_request(Request::SetEnabled {
                            plugin: id,
                            enabled,
                        });
                    }
                    self.plugins.last_picked = None;
                }
                PluginEvent::BulkUpdate => {
                    let ids: Vec<String> = std::mem::take(&mut self.plugins.picked)
                        .into_iter()
                        .collect();
                    cx.plugin_request(Request::UpdateMany { plugins: ids });
                    self.plugins.leave_picking();
                }
                PluginEvent::AskBulkUninstall(asking) => {
                    self.plugins.bulk_uninstalling = asking && !self.plugins.picked.is_empty();
                }
                PluginEvent::BulkUninstall { delete_data } => {
                    for id in std::mem::take(&mut self.plugins.picked) {
                        cx.plugin_request(Request::Uninstall {
                            plugin: id,
                            delete_data,
                        });
                    }
                    self.plugins.leave_picking();
                }
                PluginEvent::SetTurnOnInstalled(on) => {
                    cx.layout.plugin_turn_on_installed = Some(on);
                    cx.keep("plugin_turn_on_installed", on);
                    cx.plugin_request(Request::TurnOnInstalled(on));
                }
                PluginEvent::SetSkipReview(on) => {
                    cx.layout.plugin_skip_review = on;
                    cx.keep("plugin_skip_review", on);
                    cx.plugin_request(Request::SkipReview(on));
                }
                PluginEvent::Cancel => {
                    self.plugins.powerful_confirmed = false;
                    self.plugins.adding_link = false;
                    cx.plugin_request(Request::Cancel);
                }
                PluginEvent::ConfirmPowerful(ticked) => self.plugins.powerful_confirmed = ticked,
                PluginEvent::SetPowerful(enabled) => {
                    cx.client
                        .dispatch(yapfast_core::application::Action::Plugin(
                            yapfast_core::application::plugins::Action::SetPowerful(enabled),
                        ));
                    self.plugins.forget();
                }
                PluginEvent::CopyToken(_)
                | PluginEvent::CopySandboxCheck(_)
                | PluginEvent::PickSound { .. } => {}
                PluginEvent::ToggleSandboxCheck => {
                    self.plugins.sandbox_check = !self.plugins.sandbox_check;
                }
                PluginEvent::SetSound { id, event, file } => {
                    let read = match file.as_ref().map(std::fs::read) {
                        Some(Ok(bytes)) => Ok(Some(bytes)),
                        Some(Err(error)) => Err(error.to_string()),
                        None => Ok(None),
                    };
                    let done = read.and_then(|file| {
                        let plugin = yapfast_plugin_api::PluginId::parse(&id)
                            .map_err(|_| "not a plugin".to_owned())?;
                        cx.client
                            .app
                            .state
                            .plugins
                            .as_ref()
                            .ok_or_else(|| "plugins aren't running".to_owned())?
                            .set_picked_sound(&plugin, &event, file)
                    });
                    self.plugins.sound_problem = done.err();
                    self.plugins.forget();
                }
                // Settings::update opens these dialogs before dispatching here.
                PluginEvent::ChooseScript | PluginEvent::ChooseFolder => {}
                PluginEvent::InstallScript(path) => {
                    cx.plugin_request(Request::InstallScript(path));
                    self.plugins.tab = Tab::Installed;
                }
                PluginEvent::LoadFolder(path) => {
                    cx.plugin_request(Request::LoadFolder(path));
                    self.plugins.tab = Tab::Installed;
                }
                PluginEvent::AskUninstall(id) => self.plugins.uninstalling = id,
                PluginEvent::Uninstall { id, delete_data } => {
                    self.plugins.uninstalling = None;
                    if self.plugins.open.as_deref() == Some(id.as_str()) {
                        self.leave_plugin();
                    }
                    cx.plugin_request(Request::Uninstall {
                        plugin: id,
                        delete_data,
                    });
                }
                PluginEvent::Update(id) => cx.plugin_request(Request::Update { plugin: id }),
                PluginEvent::UpdateAll => cx.plugin_request(Request::UpdateAll),
                PluginEvent::RollBack(id) => cx.plugin_request(Request::RollBack { plugin: id }),
                PluginEvent::Revoke { id, permission } => {
                    cx.plugin_request(Request::Revoke {
                        plugin: id,
                        permission,
                    });
                }
                PluginEvent::SelectHook(hook) => {
                    self.plugins.selected_hook = Some(hook);
                }
                PluginEvent::EditHook(edit) => cx.plugin_request(Request::EditHook(edit)),
                PluginEvent::SetMemoryBudget(mib) => {
                    cx.plugin_request(Request::SetMemoryBudget(mib));
                }
                PluginEvent::SortInstalled(sort) => {
                    sort.key().clone_into(&mut cx.layout.plugin_sort);
                    cx.keep("plugin_sort", sort.key());
                }
                PluginEvent::SetPlaceOn { id, place, on } => {
                    if let Ok(plugin) = yapfast_plugin_api::PluginId::parse(&id) {
                        cx.dispatch(yapfast_core::application::Action::Plugin(
                            yapfast_core::application::plugins::Action::SetPlaceOn {
                                plugin,
                                place,
                                on,
                            },
                        ));
                    }
                }
                PluginEvent::SetScopeOnly { id, only } => {
                    if let Ok(plugin) = yapfast_plugin_api::PluginId::parse(&id) {
                        cx.dispatch(yapfast_core::application::Action::Plugin(
                            yapfast_core::application::plugins::Action::SetScopeOnly {
                                plugin,
                                only,
                            },
                        ));
                    }
                }
                PluginEvent::SetRateWarnings(on) => {
                    cx.layout.plugin_rate_warnings = Some(on);
                    cx.keep("plugin_rate_warnings", on);
                }
                PluginEvent::SetCredits(on) => {
                    cx.layout.plugin_credits = on;
                    cx.keep("plugin_credits", on);
                }
                PluginEvent::SetMenuRows(rows) => {
                    cx.layout.plugin_menu_rows = Some(rows);
                    cx.keep("plugin_menu_rows", rows);
                }
                PluginEvent::SetToasts(setting) => {
                    use crate::plugin_toasts::Setting;
                    match setting {
                        Setting::Corner(corner) => {
                            cx.layout.plugin_toast_corner = Some(corner.id().to_owned());
                            cx.keep("plugin_toast_corner", corner.id());
                        }
                        Setting::NewestOnTop(on_top) => {
                            cx.layout.plugin_toast_newest_on_top = on_top;
                            cx.keep("plugin_toast_newest_on_top", on_top);
                        }
                        Setting::Most(most) => {
                            cx.layout.plugin_toast_most = Some(most);
                            cx.keep("plugin_toast_most", most);
                        }
                        Setting::Seconds(seconds) => {
                            cx.layout.plugin_toast_seconds = Some(seconds);
                            cx.keep("plugin_toast_seconds", seconds);
                        }
                    }
                }
                PluginEvent::Unpin(key) => {
                    cx.layout.plugin_menu_pins.retain(|pinned| *pinned != key);
                    cx.keep("plugin_menu_pins", &cx.layout.plugin_menu_pins);
                }
                PluginEvent::SetHeavyCpu(percent) => {
                    cx.layout.plugin_heavy_cpu = Some(percent);
                    cx.keep("plugin_heavy_cpu", percent);
                }
                PluginEvent::SetHeavyMemory(mib) => {
                    cx.layout.plugin_heavy_memory = Some(mib);
                    cx.keep("plugin_heavy_memory", mib);
                }
                PluginEvent::SetIdleMinutes(minutes) => {
                    cx.plugin_request(Request::SetIdleMinutes(minutes));
                }
                PluginEvent::TurnAllOff => {
                    cx.plugin_request(Request::TurnAllOff);
                    self.plugins.forget();
                }
                PluginEvent::TurnBackOn => {
                    cx.plugin_request(Request::TurnBackOn);
                    self.plugins.forget();
                }
                PluginEvent::OpenSetting { id, key } => {
                    self.plugins.tab = Tab::Installed;
                    self.plugin(PluginEvent::Open(id), cx);
                    self.plugins.found = Some(key);
                    return;
                }
                PluginEvent::Bring(event) => self.bring_event(event, cx),
            }
            // The form borrows from what is kept here, so it is taken again
            // after every change the runtime may have answered.
            self.keep_form(cx);
        }
    }

    #[cfg(feature = "plugins")]
    /// The plugins a box can be ticked for in the list as it shows now, in
    /// the order it shows them: the marketplace's that aren't installed or on
    /// their way, or every installed one that matches the search.
    fn shown_ids(&self, cx: &Cx<'_>) -> Vec<String> {
        let view = cx.client.app.plugins_page();
        match self.plugins.tab {
            Tab::Browse => matching_listings(
                listings(&view),
                self.plugins.category.as_deref(),
                &self.plugins.search,
                MarketSort::of(&cx.layout.plugin_market_sort),
            )
            .into_iter()
            .filter(|listing| pickable(&view, &listing.id))
            .map(|listing| listing.id.clone())
            .collect(),
            Tab::Installed => {
                let matching: Vec<&Installed> = view
                    .installed
                    .iter()
                    .filter(|plugin| installed_matches(plugin, &self.plugins.installed_search))
                    .collect();
                installed::grouped(matching, Sort::of(&cx.layout.plugin_sort))
                    .into_iter()
                    .flatten()
                    .map(|plugin| plugin.id.clone())
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    #[cfg(feature = "plugins")]
    /// A box ticked or unticked. With Shift held, the ones between this and
    /// the last one touched take its new state too.
    fn pick(&mut self, id: &str, cx: &Cx<'_>) {
        let ticking = !self.plugins.picked.contains(id);
        let mut range = vec![id.to_owned()];
        if cx.modifiers.shift()
            && let Some(last) = self.plugins.last_picked.clone()
        {
            let shown = self.shown_ids(cx);
            if let (Some(from), Some(to)) = (
                shown.iter().position(|each| *each == last),
                shown.iter().position(|each| each == id),
            ) {
                range = shown[from.min(to)..=from.max(to)].to_vec();
            }
        }
        for each in range {
            if ticking {
                self.plugins.picked.insert(each);
            } else {
                self.plugins.picked.remove(&each);
            }
        }
        self.plugins.last_picked = Some(id.to_owned());
    }

    /// Lets go of the open plugin's page and what was typed on it.
    #[cfg(feature = "plugins")]
    fn leave_plugin(&mut self) {
        let page = &mut self.plugins;
        page.found = None;
        page.resetting = false;
        page.open = None;
        page.uninstalling = None;
        page.sound_problem = None;
        // Whether a part starts open is each plugin's own.
        page.folds.clear();
        page.drafts.clear();
        page.local = Default::default();
        page.form = None;
        page.trees.clear();
    }

    /// Tells a plugin that is on that its page opened, which wakes it to draw
    /// its own settings there. One that has none to show is let sleep.
    #[cfg(feature = "plugins")]
    fn wake_page(&self, id: &str, cx: &mut Cx<'_>) {
        use yapfast_core::plugins::slots::Slot;
        let view = self.plugins.view(&cx.client.app);
        let draws = view.plugin(id).is_some_and(|plugin| {
            plugin.enabled
                && (!plugin.settings.schema.settings.is_empty()
                    || cx
                        .state()
                        .plugin_slots
                        .as_deref()
                        .is_some_and(|slots| slots.drawn_by(id, Slot::SettingsPage).is_some()))
        });
        if draws {
            cx.dispatch(yapfast_core::application::Action::PluginInput(
                yapfast_core::plugins::Input::Widget {
                    plugin: id.to_owned(),
                    slot: Slot::SettingsPage,
                    id: OPENED.to_owned(),
                    value: String::new(),
                    subject: String::new(),
                },
            ));
        }
    }

    /// Hands an edit to the runtime, for the open plugin.
    #[cfg(feature = "plugins")]
    fn edit(&self, cx: &mut Cx<'_>, plugin: Option<&str>, edit: Option<Edit>) {
        if let (Some(plugin), Some(edit)) = (plugin, edit) {
            cx.plugin_request(Request::Setting {
                plugin: plugin.to_owned(),
                edit,
            });
        }
    }

    /// Takes the open plugin's form and widget trees into the page, where a
    /// drawing can borrow them.
    #[cfg(feature = "plugins")]
    fn keep_form(&mut self, cx: &Cx<'_>) {
        // Whatever was asked may have changed what the page shows.
        self.plugins.forget();
        let Some(id) = self.plugins.open.clone() else {
            self.plugins.form = None;
            self.plugins.trees.clear();
            return;
        };
        let view = self.plugins.view(&cx.client.app);
        let Some(plugin) = view.plugin(&id) else {
            self.plugins.form = None;
            self.plugins.trees.clear();
            return;
        };
        self.plugins.form = Some(plugin.settings.clone());
        self.plugins.trees = plugin.settings.widgets.clone();
        // An editor for each multi-line setting, holding its saved text; one
        // already made keeps what the person is typing.
        let multiline: Vec<(String, String)> = plugin
            .settings
            .schema
            .settings
            .iter()
            .filter(|setting| matches!(&setting.kind, SettingKind::String(text) if text.multiline))
            .map(|setting| {
                let saved = match plugin.settings.values.get(&setting.key) {
                    Some(Value::Text(text)) => text.clone(),
                    _ => String::new(),
                };
                (setting.key.clone(), saved)
            })
            .collect();
        self.plugins
            .areas
            .retain(|key, _| multiline.iter().any(|(kept, _)| kept == key));
        for (key, saved) in multiline {
            self.plugins.areas.entry(key).or_insert_with(|| {
                let draft = crate::field::Draft::default();
                draft.reset(&saved);
                draft
            });
        }
        // The settings page's cells named by a setting's key show its value.
        self.plugins.local.bound = plugin
            .settings
            .values
            .0
            .iter()
            .filter_map(|(key, value)| Some((key.clone(), value_text(value)?)))
            .collect();
    }

    /// A cell of a plugin's drawing on its page was used. A widget setting's
    /// goes to the plugin; on its own settings page, a cell whose id is one
    /// of its settings' keys sets that setting (kept, and told to the plugin
    /// as a change), and any other goes to the plugin as a slot's would.
    #[cfg(feature = "plugins")]
    fn plugin_act(
        &mut self,
        cx: &mut Cx<'_>,
        plugin: Option<String>,
        key: Option<String>,
        act: crate::plugin_tree::Act,
    ) {
        let Some(plugin) = plugin else {
            return;
        };
        if !self.plugins.local.apply(&act) {
            return;
        }
        let (crate::plugin_tree::Act::Set { id, value }
        | crate::plugin_tree::Act::Edit { id, value }) = act
        else {
            return;
        };
        if let Some(key) = key {
            cx.plugin_request(Request::SettingWidget {
                plugin,
                key,
                id,
                value,
            });
            return;
        }
        if let Some(kind) = self.kind_of(&id) {
            let input = match kind {
                SettingKind::Bool { .. } => Input::Bool(value == "true"),
                _ => Input::Text(value),
            };
            self.edit(
                cx,
                Some(&plugin),
                Some(Edit::Set {
                    key: id,
                    value: input,
                }),
            );
            return;
        }
        cx.dispatch(yapfast_core::application::Action::PluginInput(
            yapfast_core::plugins::Input::Widget {
                plugin,
                slot: yapfast_core::plugins::slots::Slot::SettingsPage,
                id,
                value,
                subject: String::new(),
            },
        ));
    }

    #[cfg(feature = "plugins")]
    fn kind_of(&self, key: &str) -> Option<SettingKind> {
        let form = self.plugins.form.as_ref()?;
        Some(form.schema.setting(key)?.kind.clone())
    }

    #[cfg(feature = "plugins")]
    fn field_kind_of(&self, key: &str, field: &str) -> Option<SettingKind> {
        let form = self.plugins.form.as_ref()?;
        let SettingKind::List { fields, .. } = &form.schema.setting(key)?.kind else {
            return None;
        };
        fields
            .iter()
            .find(|spec| spec.key == field)
            .map(|spec| spec.kind.clone())
    }
}

/// The id of the input a plugin is told its settings page opened with: not a
/// cell's, which are plain names.
#[cfg(feature = "plugins")]
pub const OPENED: &str = "#opened";

/// A setting's value as a cell of the plugin's page shows it.
#[cfg(feature = "plugins")]
fn value_text(value: &Value) -> Option<String> {
    Some(match value {
        Value::Bool(on) => on.to_string(),
        Value::Text(text) => text.clone(),
        Value::Number(number) => trim(*number),
        Value::Integer(number) => number.to_string(),
        Value::Many(ids) => ids.join(","),
        Value::List(_) => return None,
    })
}

/// The edit a submitted text field makes, by its address.
#[cfg(feature = "plugins")]
fn submit_edit(at: &str, text: String) -> Option<Edit> {
    // A setting's own field is named by its key alone.
    let Some((key, rest)) = at.split_once('/') else {
        return Some(Edit::Set {
            key: at.to_owned(),
            value: Input::Text(text),
        });
    };
    match rest.split_once('/') {
        Some((row, field)) => Some(Edit::SetField {
            key: key.to_owned(),
            row: row.parse().ok()?,
            field: field.to_owned(),
            value: Input::Text(text),
        }),
        None => Some(Edit::Set {
            key: key.to_owned(),
            value: Input::Text(text),
        }),
    }
}

/// What a control gave, as the setting takes it: a select's index as its
/// option's value, a slider's position as its number.
#[cfg(feature = "plugins")]
pub fn input_of(kind: &SettingKind, value: &str) -> Input {
    match kind {
        SettingKind::Bool { .. } => Input::Bool(value == "true"),
        SettingKind::Select { options, .. } => {
            let chosen = value
                .parse::<usize>()
                .ok()
                .and_then(|index| options.get(index))
                .map_or_else(|| value.to_owned(), |option| option.value.clone());
            Input::Text(chosen)
        }
        _ => Input::Text(value.to_owned()),
    }
}

impl<'a> Page<'a> {
    #[cfg(not(feature = "plugins"))]
    pub(in crate::settings) fn plugins_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        form::page([form::card(
            theme,
            form::group([
                form::title(theme, "Plugins"),
                form::note(
                    theme,
                    "This build carries no plugin system: no plugin can be \
                     installed or run.",
                ),
            ]),
        )])
    }

    #[cfg(feature = "plugins")]
    pub(in crate::settings) fn plugins_page(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let view = self.s.plugins.view(self.cx.app);
        let mut parts = Vec::new();
        parts.extend(self.page_notices(&view));
        if let Some(id) = &self.s.plugins.open {
            parts.extend(self.plugin_detail(theme, &view, id));
            return form::page(parts);
        }
        if self.s.plugins.tab == Tab::FromClient {
            parts.extend(self.bring_tab(theme, &view));
            return form::page(parts);
        }
        parts.push(self.tabs(&view));
        parts.extend(match self.s.plugins.tab {
            Tab::Installed => self.installed_tab(theme, &view),
            Tab::Browse => self.browse_tab(theme, &view),
            Tab::Options => self.options_tab(theme, &view),
            Tab::FromClient => Vec::new(),
        });
        form::page(parts)
    }

    /// Where in the page this is, for Settings' header: the plugin open or
    /// the screen Add plugin opened, with what goes back from it.
    #[cfg(feature = "plugins")]
    pub(in crate::settings) fn plugin_crumb(self) -> Option<(String, Message)> {
        let page = &self.s.plugins;
        if let Some(id) = &page.open {
            let view = page.view(self.cx.app);
            let name = view.plugin(id).map_or_else(
                || {
                    listings(&view)
                        .iter()
                        .find(|listing| listing.id == *id)
                        .map_or_else(|| id.clone(), |listing| listing.name.clone())
                },
                |plugin| plugin.name.clone(),
            );
            return Some((name, plugin_message(PluginEvent::Back)));
        }
        (page.tab == Tab::FromClient).then(|| {
            (
                "From another client".to_owned(),
                plugin_message(PluginEvent::Tab(Tab::Installed)),
            )
        })
    }

    /// What has to be heard before anything else on the page: that no plugin
    /// can run here, and what Yapfast last said, which its own strip says
    /// behind these settings.
    #[cfg(feature = "plugins")]
    fn page_notices(self, view: &page::View) -> Vec<Element<'a, Message>> {
        let look = self.cx.look;
        let theme = look.theme;
        let stopped = match &view.helper {
            Helper::Missing => Some((
                "Plugins can't run here",
                "The yapfast-plugins helper isn't beside Yapfast. Installing Yapfast again puts it \
                 back.",
            )),
            Helper::Crashed => Some((
                "Plugins are off until Yapfast restarts",
                "The helper that runs them crashed three times in a minute.",
            )),
            Helper::Running { .. } | Helper::Stopped => None,
        };
        let stopped = stopped.map(|(title, words)| {
            theme_kit::notice(
                look,
                Icon::TriangleAlert,
                theme.danger,
                title,
                Some(words.to_owned()),
                Vec::new(),
            )
        });
        let said = self
            .cx
            .state
            .notice
            .as_deref()
            .map(str::to_owned)
            .map(|notice| {
                theme_kit::notice(
                    look,
                    Icon::Bell,
                    theme.secondary,
                    notice,
                    None,
                    vec![
                        controls::action(
                            theme,
                            "Dismiss",
                            ActionKind::Plain,
                            Some(Message::DismissNotice),
                        )
                        .small()
                        .into(),
                    ],
                )
            });
        stopped.into_iter().chain(said).collect()
    }

    /// Installed, Browse and Options, underlined as Themes' tabs, with Add
    /// plugin at the strip's end for what isn't in the marketplace.
    #[cfg(feature = "plugins")]
    fn tabs(self, view: &page::View) -> Element<'a, Message> {
        let look = self.cx.look;
        let theme = look.theme;
        let current = self.s.plugins.tab;
        let listed = listings(view)
            .iter()
            .filter(|listing| listing.kind == page::Kind::Plugin)
            .count();
        let counted = |name: &str, count: usize| {
            if count == 0 {
                name.to_owned()
            } else {
                format!("{name} {count}")
            }
        };
        let strip = theme_kit::tabs(
            theme,
            [
                (counted("Installed", view.installed.len()), Tab::Installed),
                (counted("Browse", listed), Tab::Browse),
                ("Options".to_owned(), Tab::Options),
            ]
            .map(|(label, tab)| (label, tab == current, plugin_message(PluginEvent::Tab(tab)))),
        );
        let add = menu(
            look,
            self.s.plugins.dropdown.as_deref() == Some(ADD_MENU),
            controls::action(
                theme,
                "Add plugin",
                ActionKind::Plain,
                Some(toggle_menu(self.s, ADD_MENU)),
            )
            .icon(look.icon(Icon::Plus, 16, crate::theme::rgb(theme.text)))
            .small(),
            vec![
                MenuRow::new(Icon::Link, "From a link", PluginEvent::AddLink(true)),
                MenuRow::new(Icon::File, "From a file", PluginEvent::ChooseScript),
                MenuRow::new(
                    Icon::Download,
                    "From another client",
                    PluginEvent::Tab(Tab::FromClient),
                ),
                MenuRow::new(
                    Icon::Folder,
                    "Load development folder",
                    PluginEvent::ChooseFolder,
                )
                .apart(),
            ],
        );
        iced::widget::stack![
            strip,
            container(add)
                .align_right(Length::Fill)
                .center_y(theme_kit::TABS - 4.0)
        ]
        .into()
    }

    /// Whether the page is too narrow for a search with controls beside it.
    #[cfg(feature = "plugins")]
    fn narrow(self) -> bool {
        use crate::settings::{MARGIN, NAV};
        let room = self.cx.look.window.width - NAV - 2.0 * (MARGIN + form::PAGE_SIDE);
        room < 520.0
    }

    /// A tab's search with `rest` at its end, or under it on a narrow page.
    #[cfg(feature = "plugins")]
    fn beside_search(
        self,
        search: impl Into<Element<'a, Message>>,
        rest: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        if self.narrow() {
            return column![search.into(), rest.into()].spacing(8).into();
        }
        row![search.into(), rest.into()]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
    }

    /// The search field of Installed and of Browse: a magnifier at its right
    /// while it's empty, a button that clears it once something is typed.
    /// Ctrl+F puts the keys in it.
    #[cfg(feature = "plugins")]
    fn search_box(
        self,
        theme: &Theme,
        id: &'static str,
        placeholder: &'a str,
        typed: &'a str,
        changed: fn(String) -> PluginEvent,
    ) -> Element<'a, Message> {
        let look = self.cx.look;
        let field = form::field(theme, id, placeholder, typed)
            .on_input(move |text| plugin_message(changed(text)))
            .padding(iced::Padding {
                top: 9.0,
                right: 40.0,
                bottom: 9.0,
                left: 12.0,
            });
        let end: Element<'a, Message> = if typed.is_empty() {
            look.glyph(Icon::Search, 18, theme.muted).into()
        } else {
            look.icon_button(
                Icon::X,
                "Clear search",
                plugin_message(changed(String::new())),
            )
            .size(28.0, 16)
            .into()
        };
        iced::widget::stack![
            field,
            container(end)
                .padding(iced::Padding {
                    right: 8.0,
                    ..iced::Padding::ZERO
                })
                .align_right(Length::Fill)
                .center_y(Length::Fill),
        ]
        .into()
    }

    /// What the person chose to mark plugins heavy by, or the defaults.
    #[cfg(feature = "plugins")]
    fn heavy_marks(self) -> (u32, u32) {
        (
            self.cx.layout.plugin_heavy_cpu.unwrap_or(HEAVY_CPU_DEFAULT),
            self.cx
                .layout
                .plugin_heavy_memory
                .unwrap_or(HEAVY_MEMORY_DEFAULT),
        )
    }

    /// The rows of the manifest's settings form that show now: those `keys`
    /// names, or all of them when it names none.
    #[cfg(feature = "plugins")]
    fn setting_rows(self, theme: &'a Theme, keys: &[String]) -> Vec<Element<'a, Message>> {
        let Some(form_state) = self.s.plugins.form.as_ref() else {
            return Vec::new();
        };
        let schema = &form_state.schema;
        let states = schema.states(&form_state.values);
        let mut rows: Vec<Element<'a, Message>> = Vec::new();
        for (setting, state) in schema.settings.iter().zip(states) {
            if setting.hidden || !state.shown || !(keys.is_empty() || keys.contains(&setting.key)) {
                continue;
            }
            let value = form_state.values.get(&setting.key);
            let refused = form_state
                .refused
                .get(&address(&setting.key, None))
                .map(|refused: &Refused| refused.message.clone());
            let row = self.setting_row(theme, setting, value, state.enabled, refused, form_state);
            let found = self.s.plugins.found.as_deref() == Some(setting.key.as_str());
            rows.push(search::marked(theme, &setting.key, found, row));
        }
        rows
    }

    #[cfg(feature = "plugins")]
    fn setting_row(
        self,
        theme: &'a Theme,
        setting: &'a settings::Setting,
        value: Option<&'a Value>,
        enabled: bool,
        refused: Option<String>,
        form_state: &'a Form,
    ) -> Element<'a, Message> {
        let key = setting.key.clone();
        let look = self.cx.look;
        // As Settings' own rows: the label (15 px) with what it does under
        // it (13 px, muted); a switch or a drop-down at the row's end, a
        // field or a slider under the words.
        let refused_line = |refused: Option<String>| {
            refused.map(|refused| text(refused).size(13).color(theme.danger))
        };
        match &setting.kind {
            SettingKind::Bool { .. } => {
                let on = matches!(value, Some(Value::Bool(true)));
                let next = if on { "false" } else { "true" }.to_owned();
                let switch = form::switch(
                    setting.label.as_str(),
                    on,
                    enabled.then(|| {
                        plugin_message(PluginEvent::Set {
                            key: key.clone(),
                            value: next,
                        })
                    }),
                )
                .description(setting.description.as_str())
                .view(look);
                return column![switch]
                    .push(refused_line(refused))
                    .spacing(4)
                    .into();
            }
            SettingKind::Select { options, .. } => {
                let current = match value {
                    Some(Value::Text(chosen)) => options.iter().position(|o| &o.value == chosen),
                    _ => None,
                };
                let labelled_options: Vec<String> =
                    options.iter().map(|o| o.label.clone()).collect();
                let at = format!("select:{key}");
                let open = self.s.plugins.dropdown.as_deref() == Some(at.as_str());
                let list = form::dropdown(
                    labelled_options,
                    current,
                    open,
                    plugin_message(PluginEvent::Dropdown(if open { None } else { Some(at) })),
                    move |index| {
                        plugin_message(PluginEvent::Set {
                            key: key.clone(),
                            value: index.to_string(),
                        })
                    },
                )
                .width(Length::Fixed(SELECT_WIDTH))
                .enabled(enabled)
                .view(look);
                let words: Element<'a, Message> = if setting.description.is_empty() {
                    text(setting.label.as_str())
                        .size(15)
                        .color(theme.text)
                        .into()
                } else {
                    labelled(theme, setting.label.as_str(), setting.description.as_str())
                };
                return column![form::beside(words, list)]
                    .push(refused_line(refused))
                    .spacing(4)
                    .into();
            }
            SettingKind::Heading => {
                let mut heading = column![form::heading(theme, setting.label.to_uppercase())];
                if !setting.description.is_empty() {
                    heading = heading.push(form::note(theme, setting.description.clone()));
                }
                return heading.spacing(4).into();
            }
            SettingKind::Colour { .. } => {
                let s = self.s;
                let typed: &'a str = match s.plugins.drafts.get(&key) {
                    Some(typed) => typed.as_str(),
                    None => match value {
                        Some(Value::Text(code)) => code.as_str(),
                        _ => "",
                    },
                };
                let colour = yapfast_core::plugins::ui::parse_colour(typed).map(|argb| {
                    let [a, r, g, b] = argb.to_be_bytes();
                    Color::from_rgba8(r, g, b, f32::from(a) / 255.0)
                });
                let wrong = !typed.trim().is_empty() && colour.is_none();
                let shown = colour.unwrap_or(theme.sunken);
                let row = form::colour_row(theme, setting.label.as_str(), shown, typed, wrong, {
                    let key = key.clone();
                    move |text| {
                        plugin_message(PluginEvent::Colour {
                            key: key.clone(),
                            text,
                        })
                    }
                });
                let mut row = column![row].spacing(4);
                if !setting.description.is_empty() {
                    row = row.push(form::note(theme, setting.description.clone()));
                }
                return row.push(refused_line(refused)).into();
            }
            SettingKind::Pick { what, multiple, .. } => {
                return self.picker_row(
                    theme,
                    setting,
                    *what,
                    *multiple,
                    value,
                    enabled,
                    refused_line(refused),
                );
            }
            _ => {}
        }
        let label = text(setting.label.as_str()).size(15).color(if enabled {
            theme.text
        } else {
            theme.muted
        });
        let mut rows = if enabled && matches!(setting.kind, SettingKind::List { .. }) {
            column![
                row![
                    label,
                    text("Changes save automatically")
                        .size(13)
                        .color(theme.muted)
                ]
                .spacing(12)
                .align_y(Alignment::Center)
                .wrap()
            ]
        } else {
            column![label]
        }
        .spacing(4);
        if !setting.description.is_empty() {
            rows = rows.push(form::note(theme, setting.description.clone()));
        }
        let control: Element<'a, Message> = match &setting.kind {
            SettingKind::Bool { .. }
            | SettingKind::Select { .. }
            | SettingKind::Heading
            | SettingKind::Colour { .. }
            | SettingKind::Pick { .. } => return Space::new().into(),
            SettingKind::String(spec) if spec.multiline => {
                let Some(draft) = self.s.plugins.areas.get(&key) else {
                    return rows.into();
                };
                let colors = crate::field::Colors {
                    ground: theme.sunken,
                    text: if enabled { theme.text } else { theme.muted },
                    placeholder: theme.muted,
                    selection: theme.selection,
                };
                let at = key.clone();
                let area = crate::field::Field::new(
                    draft,
                    iced::widget::Id::from(format!("plugin-setting-{key}")),
                    spec.placeholder.clone(),
                    move |event| match event {
                        crate::field::Event::Edited(text, _) => {
                            plugin_message(PluginEvent::Multiline {
                                key: at.clone(),
                                text,
                            })
                        }
                        _ => plugin_message(PluginEvent::Tick),
                    },
                    colors,
                )
                .enabled(enabled)
                .breaks()
                .size(14.0)
                .line_height(20.0)
                .lines(5.0)
                .padding(iced::Padding::from([8.0, 10.0]))
                .radius(6.0)
                .ring(crate::style::faded(theme.accent, 0.8));
                let typed = self.s.plugins.drafts.contains_key(&key);
                column![
                    area,
                    controls::action(
                        theme,
                        "Save",
                        ActionKind::Plain,
                        (enabled && typed).then(|| plugin_message(PluginEvent::Save(key.clone()))),
                    )
                    .small(),
                ]
                .spacing(6)
                .into()
            }
            SettingKind::String(_) | SettingKind::Number(_) | SettingKind::Integer { .. } => {
                self.setting_input(theme, key, &setting.label, &setting.kind, value, enabled)
            }
            SettingKind::Slider(range) => {
                let number = match value {
                    Some(Value::Number(number)) => *number,
                    _ => range.default,
                };
                let (min, max) = (range.min.unwrap_or(0.0), range.max.unwrap_or(100.0));
                let step = range.step;
                let span = (max - min).max(f64::EPSILON);
                let position = ((number - min) / span).clamp(0.0, 1.0);
                const STEPS: u32 = 1000;
                let current = (position * f64::from(STEPS)).round() as u32;
                // The row's label is over it already, and its value is
                // the setting's own, not a share of the track.
                controls::slider("", current, STEPS, {
                    let key = key.clone();
                    move |chosen| {
                        let value = min + span * f64::from(chosen) / f64::from(STEPS);
                        plugin_message(PluginEvent::Set {
                            key: key.clone(),
                            value: trim(snap(value, min, max, step)),
                        })
                    }
                })
                .step(1)
                .mark(false)
                .shown(trim(number))
                .view(theme)
            }
            SettingKind::List {
                fields, max_rows, ..
            } => {
                let records = match value {
                    Some(Value::List(records)) => records,
                    _ => return rows.into(),
                };
                let mut lines: Vec<Element<'a, Message>> = Vec::new();
                for (index, record) in records.iter().enumerate() {
                    if index > 0 {
                        lines.push(form::rule(theme));
                    }
                    let move_row = |label, to| {
                        controls::action(
                            theme,
                            label,
                            ActionKind::Ghost,
                            enabled.then(|| {
                                plugin_message(PluginEvent::MoveRow {
                                    key: key.clone(),
                                    row: index,
                                    to,
                                })
                            }),
                        )
                        .small()
                    };
                    let actions = row![]
                        .push((index > 0).then(|| move_row("Move up", index as i32 - 1)))
                        .push(
                            (index + 1 < records.len())
                                .then(|| move_row("Move down", index as i32 + 1)),
                        )
                        .push(
                            controls::action(
                                theme,
                                "Remove",
                                ActionKind::Ghost,
                                enabled.then(|| {
                                    plugin_message(PluginEvent::RemoveRow {
                                        key: key.clone(),
                                        row: index,
                                    })
                                }),
                            )
                            .small(),
                        )
                        .spacing(4)
                        .wrap();
                    lines.push(form::beside(
                        form::heading(theme, format!("ROW {}", index + 1)),
                        actions,
                    ));
                    // Fields and switches have different heights. Give
                    // each its own grid that stacks on a narrow page.
                    let (mut inputs, mut switches) = (Vec::new(), Vec::new());
                    for field in fields {
                        let group = if matches!(field.kind, SettingKind::Bool { .. }) {
                            &mut switches
                        } else {
                            &mut inputs
                        };
                        group.push(self.list_field(
                            theme,
                            &key,
                            index,
                            field,
                            record.get(&field.key),
                            enabled,
                        ));
                    }
                    for cells in [inputs, switches] {
                        if cells.len() <= 1 {
                            lines.extend(cells);
                        } else {
                            lines.push(
                                iced::widget::Grid::from_vec(cells)
                                    .fluid(480)
                                    .height(Length::Shrink)
                                    .spacing(12)
                                    .into(),
                            );
                        }
                    }
                }
                if enabled && records.len() < *max_rows {
                    let add: Element<'a, Message> = controls::action(
                        theme,
                        "Add",
                        ActionKind::Plain,
                        Some(plugin_message(PluginEvent::AddRow(key.clone()))),
                    )
                    .small()
                    .into();
                    lines.push(add);
                }
                rows = rows.push(column(lines).spacing(12));
                return rows.into();
            }
            SettingKind::Widget => {
                let tree = form_state
                    .widgets
                    .get(&key)
                    .or_else(|| self.s.plugins.trees.get(&key));
                match tree {
                    Some(tree) => plugin_tree::draw(
                        plugin_tree::Paint {
                            look: self.cx.look,
                            local: &self.s.plugins.local,
                            images: &self.cx.plugin_kept.images,
                            plugin: self.s.plugins.open.as_deref().unwrap_or_default(),
                            slot: yapfast_core::plugins::slots::Slot::SettingsPage,
                            owner: "",
                        },
                        tree,
                        {
                            let key = key.clone();
                            move |act| {
                                plugin_message(PluginEvent::Act {
                                    key: Some(key.clone()),
                                    act,
                                })
                            }
                        },
                    ),
                    None => form::note(theme, "The plugin hasn't drawn this yet."),
                }
            }
        };
        rows = rows.push(container(control).width(Length::Fill));
        rows = rows.push(refused_line(refused));
        form::group([rows.into()])
    }

    /// The people, channels, servers or roles this account knows, by the id
    /// a picker keeps and the name it shows: friends and the people of DMs
    /// and the open member list; text channels with their server; servers;
    /// each server's roles with its name.
    #[cfg(feature = "plugins")]
    fn pick_options(self, what: settings::Picked) -> Vec<(String, String)> {
        let state = self.cx.state;
        let server_name = |id: &str| {
            state
                .servers
                .iter()
                .find(|server| server.id == id)
                .map(|server| server.name.clone())
        };
        let mut options: Vec<(String, String)> = Vec::new();
        let mut add = |id: String, name: String| {
            if !id.is_empty() && !options.iter().any(|(known, _)| *known == id) {
                options.push((id, name));
            }
        };
        match what {
            settings::Picked::Person => {
                for friend in &state.friends {
                    add(friend.id.clone(), friend.name.clone());
                }
                for room in state.rooms.iter().filter(|room| room.direct) {
                    if let Some(person) = &room.person {
                        add(person.clone(), room.name.clone());
                    }
                }
                if let Some(members) = state
                    .members
                    .as_ref()
                    .and_then(|members| members.as_ref().ok())
                {
                    for member in members.iter() {
                        add(member.id.clone(), member.name.clone());
                    }
                }
            }
            settings::Picked::Channel => {
                for room in state
                    .rooms
                    .iter()
                    .filter(|room| !room.direct && !room.voice)
                {
                    let Some((guild, _)) = yapfast_core::discord::parse_room(&room.id) else {
                        continue;
                    };
                    let server = server_name(&yapfast_core::discord::server_id(guild))
                        .map_or_else(String::new, |name| format!(" \u{b7} {name}"));
                    add(room.id.clone(), format!("#{}{server}", room.name));
                }
            }
            settings::Picked::Server => {
                for server in state.servers.iter().filter(|server| server.discord) {
                    add(server.id.clone(), server.name.clone());
                }
            }
            settings::Picked::Role => {
                for server in state.servers.iter().filter(|server| server.discord) {
                    for role in self.cx.app.server_roles(&server.id) {
                        add(
                            format!("{}:{}", server.id, role.id),
                            format!("{} \u{b7} {}", role.name, server.name),
                        );
                    }
                }
            }
        }
        options
    }

    /// A picker setting: a drop-down of what this account knows, with None
    /// first; with `multiple`, the ones picked each with Remove, and a
    /// drop-down that adds another.
    #[cfg(feature = "plugins")]
    #[allow(clippy::too_many_arguments, reason = "one row's parts, each read once")]
    fn picker_row(
        self,
        theme: &Theme,
        setting: &'a settings::Setting,
        what: settings::Picked,
        multiple: bool,
        value: Option<&'a Value>,
        enabled: bool,
        refused: Option<iced::widget::Text<'a>>,
    ) -> Element<'a, Message> {
        let look = self.cx.look;
        let key = setting.key.clone();
        let options = self.pick_options(what);
        let name_of = |id: &str| {
            options
                .iter()
                .find(|(known, _)| known == id)
                .map_or_else(|| id.to_owned(), |(_, name)| name.clone())
        };
        let words: Element<'a, Message> = if setting.description.is_empty() {
            text(setting.label.as_str())
                .size(15)
                .color(theme.text)
                .into()
        } else {
            labelled(theme, setting.label.as_str(), setting.description.as_str())
        };
        let at = format!("pick:{key}");
        let open = self.s.plugins.dropdown.as_deref() == Some(at.as_str());
        let toggle = plugin_message(PluginEvent::Dropdown(if open { None } else { Some(at) }));
        if !multiple {
            let chosen = match value {
                Some(Value::Text(id)) => id.clone(),
                _ => String::new(),
            };
            let mut labels = vec!["None".to_owned()];
            labels.extend(options.iter().map(|(_, name)| name.clone()));
            // One picked that this account doesn't know now keeps its id.
            let mut ids: Vec<String> = vec![String::new()];
            ids.extend(options.iter().map(|(id, _)| id.clone()));
            if !chosen.is_empty() && !ids.contains(&chosen) {
                labels.push(chosen.clone());
                ids.push(chosen.clone());
            }
            let current = ids.iter().position(|id| *id == chosen);
            let list = form::dropdown(labels, current, open, toggle, move |index| {
                plugin_message(PluginEvent::Set {
                    key: key.clone(),
                    value: ids.get(index).cloned().unwrap_or_default(),
                })
            })
            .width(Length::Fixed(SELECT_WIDTH))
            .enabled(enabled)
            .view(look);
            return column![form::beside(words, list)]
                .push(refused)
                .spacing(4)
                .into();
        }
        let picked: Vec<String> = match value {
            Some(Value::Many(ids)) => ids.clone(),
            _ => Vec::new(),
        };
        let mut lines: Vec<Element<'a, Message>> = Vec::new();
        for (index, id) in picked.iter().enumerate() {
            let mut rest = picked.clone();
            rest.remove(index);
            lines.push(
                row![
                    text(name_of(id))
                        .size(14)
                        .color(theme.text)
                        .width(Length::Fill)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    controls::action(
                        theme,
                        "Remove",
                        ActionKind::Ghost,
                        enabled.then(|| {
                            plugin_message(PluginEvent::Set {
                                key: key.clone(),
                                value: rest.join("\n"),
                            })
                        }),
                    )
                    .small(),
                ]
                .spacing(8)
                .align_y(Alignment::Center)
                .into(),
            );
        }
        let left: Vec<(String, String)> = options
            .iter()
            .filter(|(id, _)| !picked.contains(id))
            .cloned()
            .collect();
        if enabled && !left.is_empty() && picked.len() < settings::PICKED {
            let labels: Vec<String> = left.iter().map(|(_, name)| name.clone()).collect();
            let picked = picked.clone();
            lines.push(
                form::dropdown(labels, None, open, toggle, move |index| {
                    let mut next = picked.clone();
                    if let Some((id, _)) = left.get(index) {
                        next.push(id.clone());
                    }
                    plugin_message(PluginEvent::Set {
                        key: key.clone(),
                        value: next.join("\n"),
                    })
                })
                .width(Length::Fixed(SELECT_WIDTH))
                .view(look),
            );
        }
        if picked.is_empty() {
            lines.insert(0, form::note(theme, "None picked."));
        }
        column![words, column(lines).spacing(6)]
            .push(refused)
            .spacing(8)
            .into()
    }

    /// One field of a list's row.
    #[cfg(feature = "plugins")]
    fn list_field(
        self,
        theme: &Theme,
        key: &str,
        row: usize,
        field: &'a settings::Field,
        value: Option<&'a Value>,
        enabled: bool,
    ) -> Element<'a, Message> {
        let look = self.cx.look;
        if let SettingKind::Bool { .. } = field.kind {
            let on = matches!(value, Some(Value::Bool(true)));
            return form::switch(
                field.label.as_str(),
                on,
                enabled.then(|| {
                    plugin_message(PluginEvent::SetField {
                        key: key.to_owned(),
                        row,
                        field: field.key.clone(),
                        value: (!on).to_string(),
                    })
                }),
            )
            .view(look);
        }
        let at = address(key, Some((row, &field.key)));
        let refused = self
            .s
            .plugins
            .form
            .as_ref()
            .and_then(|form| form.refused.get(&at));
        let control: Element<'a, Message> = match &field.kind {
            SettingKind::Select { options, .. } => {
                let current = match value {
                    Some(Value::Text(chosen)) => options.iter().position(|o| &o.value == chosen),
                    _ => None,
                };
                let labelled: Vec<String> = options.iter().map(|o| o.label.clone()).collect();
                let open_at = format!("select:{at}");
                let open = self.s.plugins.dropdown.as_deref() == Some(open_at.as_str());
                let (key, field_key) = (key.to_owned(), field.key.clone());
                form::dropdown(
                    labelled,
                    current,
                    open,
                    plugin_message(PluginEvent::Dropdown(if open {
                        None
                    } else {
                        Some(open_at)
                    })),
                    move |index| {
                        plugin_message(PluginEvent::SetField {
                            key: key.clone(),
                            row,
                            field: field_key.clone(),
                            value: index.to_string(),
                        })
                    },
                )
                .width(Length::Fill)
                .enabled(enabled)
                .view(look)
            }
            _ => self.setting_input(theme, at, &field.label, &field.kind, value, enabled),
        };
        column![form::note(theme, field.label.as_str()), control]
            .push(refused.map(|why| form::error(theme, &why.message)))
            .spacing(4)
            .into()
    }

    /// Single-line settings and list fields save the same way. Keep refused
    /// text editable, with the reason under the field.
    #[cfg(feature = "plugins")]
    fn setting_input(
        self,
        theme: &Theme,
        at: String,
        label: &str,
        kind: &'a SettingKind,
        value: Option<&Value>,
        enabled: bool,
    ) -> Element<'a, Message> {
        let page = &self.s.plugins;
        let typed = page
            .typing
            .as_ref()
            .filter(|typing| typing.at == at)
            .map(|typing| typing.text.as_str())
            .or_else(|| {
                page.form
                    .as_ref()?
                    .refused
                    .get(&at)
                    .map(|why| why.input.as_str())
            });
        let saved;
        let shown = match (typed, value) {
            (Some(text), _) => text,
            (_, Some(Value::Text(text))) => text.as_str(),
            (_, Some(value)) => {
                saved = value_text(value).unwrap_or_default();
                &saved
            }
            _ => "",
        };
        let (placeholder, secret) = match kind {
            SettingKind::String(spec) => (spec.placeholder.as_str(), spec.secret),
            _ => ("", false),
        };
        let id = if at.contains('/') {
            format!("plugin-list-{at}")
        } else {
            format!("plugin-setting-{at}")
        };
        let hint = if placeholder == label {
            ""
        } else {
            placeholder
        };
        plugin_tree::boxed_field(theme, id, hint, shown)
            .secure(secret)
            .on_input_maybe(enabled.then_some(move |text| {
                plugin_message(PluginEvent::Draft {
                    at: at.clone(),
                    text,
                })
            }))
            .on_submit_maybe(enabled.then(|| plugin_message(PluginEvent::Submit)))
            .into()
    }
}

/// The page's menus, by the name `PluginPage::dropdown` has while one is
/// open.
#[cfg(feature = "plugins")]
const ADD_MENU: &str = "add-plugin";
#[cfg(feature = "plugins")]
const LIST_MENU: &str = "list-more";
#[cfg(feature = "plugins")]
const PLUGIN_MENU: &str = "plugin-more";
/// How wide they are.
#[cfg(feature = "plugins")]
const MENU: f32 = 248.0;

/// A row of one of the page's menus.
#[cfg(feature = "plugins")]
struct MenuRow {
    icon: Option<Icon>,
    label: std::borrow::Cow<'static, str>,
    /// Ticked, in a menu that has choices.
    chosen: bool,
    danger: bool,
    /// A line over it sets it apart from the rows before it.
    apart: bool,
    event: PluginEvent,
}

#[cfg(feature = "plugins")]
impl MenuRow {
    fn new(
        icon: impl Into<Option<Icon>>,
        label: impl Into<std::borrow::Cow<'static, str>>,
        event: PluginEvent,
    ) -> MenuRow {
        MenuRow {
            icon: icon.into(),
            label: label.into(),
            chosen: false,
            danger: false,
            apart: false,
            event,
        }
    }

    fn apart(mut self) -> MenuRow {
        self.apart = true;
        self
    }

    fn chosen(mut self, chosen: bool) -> MenuRow {
        self.chosen = chosen;
        self
    }

    fn danger(mut self) -> MenuRow {
        self.danger = true;
        self
    }
}

/// What opens the menu `name`, or closes it while it's open.
#[cfg(feature = "plugins")]
fn toggle_menu(settings: &Settings, name: &str) -> Message {
    let open = settings.plugins.dropdown.as_deref() == Some(name);
    plugin_message(PluginEvent::Dropdown((!open).then(|| name.to_owned())))
}

/// `base` with a menu of `rows` under it while `open`, their right edges
/// level.
#[cfg(feature = "plugins")]
fn menu<'a>(
    look: crate::look::Look<'a>,
    open: bool,
    base: impl Into<Element<'a, Message>>,
    rows: Vec<MenuRow>,
) -> Element<'a, Message> {
    use crate::controls::{Check, Item, Light};
    use crate::popover::{Popover, Side, Width};
    let popup = open.then(|| {
        let mut list = column![].spacing(2);
        for each in rows {
            if each.apart {
                list = list.push(controls::menu_separator(look.theme));
            }
            let item = Item {
                label: each.label,
                icon: each.icon,
                danger: each.danger,
                slot: true,
                disabled: false,
                subtitle: None,
                check: if each.chosen {
                    Check::Current
                } else {
                    Check::None
                },
            };
            list = list.push(look.menu_item(item, Light::Pointer, plugin_message(each.event)));
        }
        iced::widget::opaque(
            container(list)
                .padding(6)
                .width(Length::Fill)
                .style(controls::menu_panel(look.theme)),
        )
    });
    Popover::new(base, popup, Side::Below)
        .width(Width::Own(MENU))
        .right()
        .gap(4.0)
        .outside(plugin_message(PluginEvent::Dropdown(None)))
        .into()
}

/// What an update goes to, for a button or a tag: its version, or "new build"
/// when it is the version already installed with another module.
#[cfg(feature = "plugins")]
fn update_target(version: &str, update: &page::Update) -> String {
    if !version.is_empty() && version == update.version {
        "new build".to_owned()
    } else {
        update.version.clone()
    }
}

/// Whether a plugin is stopped for this session after its failures, which
/// Restart undoes.
#[cfg(feature = "plugins")]
fn suspended(plugin: &Installed) -> bool {
    matches!(plugin.status, page::Status::Suspended(_))
}

/// Whether a marketplace plugin can be ticked: it isn't installed and
/// nothing is installing it.
#[cfg(feature = "plugins")]
fn pickable(view: &page::View, id: &str) -> bool {
    view.plugin(id).is_none()
        && !matches!(
            view.progress.get(id),
            Some(Progress::Fetching | Progress::Waiting | Progress::Installing)
        )
}

/// A row's icon and a card's, in the view's units.
#[cfg(feature = "plugins")]
const ICON: u32 = 36;

/// How wide a list's column of row actions is: Revoke, Details and the like
/// all fit, so they line up down the list whatever the words beside them.
#[cfg(feature = "plugins")]
const ACTIONS: f32 = 120.0;

/// A plugin's icon, or its first letter on the raised ground while the
/// picture isn't here (or it has none), `side` across.
#[cfg(feature = "plugins")]
fn face<'a>(
    theme: &Theme,
    icon: Option<&iced::widget::image::Handle>,
    name: &str,
    side: u32,
) -> Element<'a, Message> {
    let radius = theme.surface_radius("tile", 8.0);
    match icon {
        Some(handle) => iced::widget::image(handle.clone())
            .width(side)
            .height(side)
            .border_radius(radius)
            .into(),
        None => {
            let ground = theme.raised;
            container(
                text(
                    name.chars()
                        .next()
                        .map(|first| first.to_uppercase().collect::<String>())
                        .unwrap_or_default(),
                )
                .size(side / 2 + 1)
                .font(BOLD)
                .color(theme.secondary),
            )
            .center(side as f32)
            .style(move |_| crate::style::rounded(ground, radius))
            .into()
        }
    }
}

/// A list in a card, as a settings page lists things: a row each, a thin line
/// between rows, and the same room above and below every row.
#[cfg(feature = "plugins")]
fn list_card<'a>(theme: &Theme, rows: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    list_card_padded(theme, rows, 12)
}

/// A [`list_card`] with `pad` above and below each row.
#[cfg(feature = "plugins")]
fn list_card_padded<'a>(
    theme: &Theme,
    rows: Vec<Element<'a, Message>>,
    pad: u16,
) -> Element<'a, Message> {
    let ground = theme.sidebar;
    let mut list = column![].width(Length::Fill);
    for (at, each) in rows.into_iter().enumerate() {
        if at > 0 {
            list = list.push(form::rule(theme));
        }
        list = list.push(container(each).padding([pad, 0]).width(Length::Fill));
    }
    container(list)
        .padding([2, 16])
        .width(Length::Fill)
        .style(move |_| crate::style::rounded(ground, 8))
        .into()
}

/// One row of a list: what it says, taking the room there is and wrapping,
/// and its action in a fixed column at the end, centred against the words.
#[cfg(feature = "plugins")]
fn list_row<'a>(
    words: impl Into<Element<'a, Message>>,
    action: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    list_row_at(words, action, ACTIONS)
}

/// A [`list_row`] whose action column is `room` wide.
#[cfg(feature = "plugins")]
fn list_row_at<'a>(
    words: impl Into<Element<'a, Message>>,
    action: Option<Element<'a, Message>>,
    room: f32,
) -> Element<'a, Message> {
    let words = container(words).width(Length::Fill);
    match action {
        Some(action) => row![
            words,
            container(action)
                .width(Length::Fixed(room))
                .align_x(Alignment::End),
        ]
        .spacing(16)
        .align_y(Alignment::Center)
        .into(),
        None => words.into(),
    }
}

/// How wide a setting's drop-down is, at its row's end.
#[cfg(feature = "plugins")]
const SELECT_WIDTH: f32 = 220.0;

/// A part of a page: its heading in capitals, and what is under it close to
/// it, so the page's larger gaps fall between parts.
#[cfg(feature = "plugins")]
fn section<'a>(
    theme: &Theme,
    heading: &'a str,
    body: impl IntoIterator<Item = Element<'a, Message>>,
) -> Element<'a, Message> {
    form::group(std::iter::once(form::heading(theme, heading)).chain(body))
}

/// A setting's label and what it does, as a switch's: the way a row with a
/// dropdown or a button at its end reads like the switches around it.
#[cfg(feature = "plugins")]
fn labelled<'a>(
    theme: &Theme,
    label: impl text::IntoFragment<'a>,
    what: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    column![
        text(label).size(15).color(theme.text),
        form::note(theme, what),
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

/// A status tone as the theme's colour.
#[cfg(feature = "plugins")]
fn tone_colour(theme: &Theme, tone: Tone) -> iced::Color {
    match tone {
        Tone::Normal | Tone::Strong => theme.text,
        Tone::Muted => theme.muted,
        Tone::Success => theme.live,
        Tone::Warning => theme.loud,
        Tone::Danger => theme.danger,
    }
}

/// Where a slider's drag lands, on one of the setting's own steps counted
/// from its minimum. The track has a thousand positions and most sit between
/// steps, which the form refuses with "Use steps of 1." under a number that
/// looks right. Never past the last step that fits under `max`.
#[cfg_attr(
    not(feature = "plugins"),
    allow(
        dead_code,
        reason = "a build without the plugin system draws no plugin setting"
    )
)]
fn snap(value: f64, min: f64, max: f64, step: Option<f64>) -> f64 {
    let Some(step) = step.filter(|step| *step > 0.0 && step.is_finite()) else {
        return value;
    };
    let last = ((max - min) / step + 1e-9).floor().max(0.0);
    let steps = ((value - min) / step).round().clamp(0.0, last);
    // Ten digits drop the float dust of `min + steps * step`.
    ((min + steps * step) * 1e10).round() / 1e10
}

/// A number as a plugin reads it: no trailing zeros.
#[cfg_attr(
    not(feature = "plugins"),
    allow(
        dead_code,
        reason = "a build without the plugin system draws no plugin setting"
    )
)]
fn trim(value: f64) -> String {
    let text = format!("{value:.10}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(all(test, feature = "plugins"))]
mod tests {
    use super::*;

    #[test]
    fn a_slider_drag_lands_on_a_step_and_never_reads_as_off_step() {
        // Who Reacted: 1 to 10 in steps of 1, a drag between 5 and 6.
        assert_eq!(trim(snap(5.004, 1.0, 10.0, Some(1.0))), "5");
        assert_eq!(trim(snap(5.6, 1.0, 10.0, Some(1.0))), "6");
        assert_eq!(trim(snap(10.0, 1.0, 10.0, Some(1.0))), "10");
        assert_eq!(trim(snap(0.3, 1.0, 10.0, Some(1.0))), "1");
        // A quarter step, and a range the step doesn't divide.
        assert_eq!(trim(snap(0.31, 0.0, 1.0, Some(0.25))), "0.25");
        assert_eq!(trim(snap(9.9, 0.0, 10.0, Some(3.0))), "9");
        let schema = settings::Schema::parse(&serde_json::json!([
            { "key": "n", "type": "slider", "label": "N", "min": 1, "max": 10, "step": 1, "default": 5 }
        ]))
        .expect("schema");
        let drag = |value: f64| {
            let mut form = Form::new(Arc::new(schema.clone()), schema.defaults());
            form.edit(Edit::Set {
                key: "n".into(),
                value: Input::Text(trim(value)),
            });
            form
        };
        // The thousand-position track gives 1 + 9 * 444 / 1000 between steps.
        let between = 1.0 + 9.0 * 444.0 / 1000.0;
        assert_eq!(
            drag(between).refused["n"].message,
            "Use steps of 1.",
            "unsnapped, a drag is the false error"
        );
        let snapped = drag(snap(between, 1.0, 10.0, Some(1.0)));
        assert!(snapped.refused.is_empty(), "{:?}", snapped.refused);
        assert_eq!(snapped.values.get("n"), Some(&Value::Number(5.0)));
        // A whole number on a whole step shows no error.
        assert!(drag(5.0).refused.is_empty());
    }

    #[test]
    fn a_plugin_over_either_mark_is_heavy_and_says_why() {
        let usage = page::Usage {
            recent_cpu: std::time::Duration::from_millis(1_200),
            memory: Some(80 << 20),
            ..page::Usage::default()
        };
        // 12% of a core and 80 MiB: over 5% and 64 MiB, both said.
        let why = heavy(&usage, 5, 64).expect("heavy");
        assert!(why.contains("12%") && why.contains("80.0 MiB"), "{why}");
        assert_eq!(heavy(&usage, 25, 128), None);
        assert_eq!(heavy(&usage, u32::MAX, u32::MAX), None, "never marks");
        assert_eq!(percent(0.04), "under 0.1%");
        assert_eq!(
            processor(std::time::Duration::from_millis(65_000)),
            "1 min 5 s"
        );
        assert_eq!(count(9_812_000), "9,812,000");
        assert_eq!(Sort::of("memory"), Sort::Memory);
        assert_eq!(Sort::of("something else"), Sort::Name);
    }

    #[test]
    fn the_installed_search_finds_a_plugin_by_its_name_description_or_id() {
        let plugin = Installed {
            id: "dev.yapfast.message-logger".to_owned(),
            name: "Message Logger".to_owned(),
            description: "Keeps deleted and edited messages.".to_owned(),
            ..Installed::default()
        };
        for query in [
            "",
            "  ",
            "logger",
            "MESSAGE log",
            "deleted",
            "dev.yapfast",
            " edited ",
        ] {
            assert!(installed_matches(&plugin, query), "{query:?} finds it");
        }
        for query in ["spotify", "loggers", "yapfast.oneko"] {
            assert!(!installed_matches(&plugin, query), "{query:?} doesn't");
        }
    }

    /// An update to the version already installed is another build of it:
    /// nothing says "1.0.0 to 1.0.0".
    #[test]
    fn an_update_to_the_same_version_says_new_build() {
        let update = |version: &str| page::Update {
            version: version.into(),
            ..page::Update::default()
        };
        assert_eq!(update_target("1.0.0", &update("1.0.0")), "new build");
        assert_eq!(update_target("1.0.0", &update("1.1.0")), "1.1.0");
    }
}

/// A sound event's name as the page words it: `stream_start` as "Stream
/// start".
#[cfg(feature = "plugins")]
fn sound_label(event: &str) -> String {
    let words = event.replace('_', " ");
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => words,
    }
}
