//! Settings → Plugins: the plugins installed and what each is doing, the
//! marketplace they come from, a plugin's own page with its permissions, log
//! and settings, and the installer's review.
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
use yapfast_core::plugins::page::{
    self, Advanced, Catalog, FetchError, Find, Helper, Installed, Listing, Origin, Permission,
    Progress, Request, Step, Tone,
};
#[cfg(feature = "plugins")]
use yapfast_core::plugins::settings::{
    self, Edit, Form, Input, Kind as SettingKind, Refused, Value, address,
};
#[cfg(feature = "plugins")]
use yapfast_iced_kit::theme_page as theme_kit;

#[cfg(feature = "plugins")]
mod modals;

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
    plugin_tree,
    theme::Theme,
};

#[cfg(feature = "plugins")]
mod safe;
#[cfg(feature = "plugins")]
mod search;
#[cfg(feature = "plugins")]
pub use search::{found_settings, result_row as found_row, reveal};

#[cfg(feature = "plugins")]
mod bring;
#[cfg(feature = "plugins")]
pub use bring::{BringEvent, BringPage};

/// Which of the page's tabs shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Installed,
    Marketplace,
    FromUrl,
    /// Bringing plugins over from another client; hidden with Advanced's
    /// switch.
    FromClient,
    Advanced,
}

impl Tab {
    #[cfg_attr(
        not(feature = "plugins"),
        allow(dead_code, reason = "a build without the plugin system draws no tab")
    )]
    const ALL: [Tab; 5] = [
        Tab::Installed,
        Tab::Marketplace,
        Tab::FromUrl,
        Tab::FromClient,
        Tab::Advanced,
    ];

    #[cfg_attr(
        not(feature = "plugins"),
        allow(dead_code, reason = "a build without the plugin system draws no tab")
    )]
    fn title(self) -> &'static str {
        match self {
            Tab::Installed => "Installed",
            Tab::Marketplace => "Marketplace",
            Tab::FromUrl => "From a URL",
            Tab::FromClient => "From another client",
            Tab::Advanced => "Advanced",
        }
    }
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
    /// The marketplace's search field and the query it filters by.
    pub search: String,
    /// What the Installed tab's search field holds, which filters the
    /// installed plugins by name, description and id as it's typed.
    pub installed_search: String,
    pub query: String,
    /// The URL being installed from.
    pub url: String,
    /// The installed plugin whose page is open, by id.
    pub open: Option<String>,
    /// Which dropdown is open, by what it sets.
    pub dropdown: Option<String>,
    /// Advanced's Sandbox check shows what the helper reported.
    pub sandbox_check: bool,
    /// Text a field holds before it is submitted, by setting key or
    /// `key/row/field`.
    pub drafts: BTreeMap<String, String>,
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
    /// Whether the marketplace was asked for since the page opened.
    pub asked: bool,
    /// The plugin whose Uninstall was pressed, while the page asks whether to
    /// keep its data.
    pub uninstalling: Option<String>,
    /// The open plugin's own settings page shows, rather than its details.
    pub custom: bool,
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
impl PluginPage {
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
    /// The switch in Advanced that lets plugins use powerful permissions.
    SetPowerful(bool),
    /// The red install dialog's "I understand" box.
    ConfirmPowerful(bool),
    /// Copies a plugin's local endpoint token.
    CopyToken(String),
    /// Shows or hides what the plugin helper reported of its sandbox, in
    /// Advanced.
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
    /// A tag of the marketplace's switched on or off, by its lowercase name.
    Tag(String),
    /// Every tag of the marketplace's switched off.
    ClearTags,
    /// The marketplace's order.
    SortMarket(MarketSort),
    /// The marketplace's list or cards switch: cards when true. It is kept
    /// in the layout.
    MarketView(bool),
    Url(String),
    /// Opens an installed plugin's own page.
    Open(String),
    /// Leaves it, for the list.
    Back,
    /// Opens or closes a dropdown, by what it sets.
    Dropdown(Option<String>),
    /// A field took a keystroke, before it is submitted.
    Draft {
        at: String,
        text: String,
    },
    /// A field is submitted: its text becomes the setting's value.
    Submit(String),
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
    /// Opens an installed plugin's own settings page.
    OpenSettings(String),
    /// Starts a plugin again: after it ran out of memory, or the devtools'
    /// Reload.
    Restart(String),
    /// Turns the devtools on or off (Advanced).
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
    Install(String),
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
    /// Advanced's switch for installing what asks for nothing risky without a
    /// review.
    SetSkipReview(bool),
    /// Advanced's switch for turning a plugin on once it is installed.
    SetTurnOnInstalled(bool),
    /// Opens the system picker for a plugin's `.wasm` file.
    ChooseWasm,
    /// Opens the system picker for a local plugin repository.
    ChooseFolder,
    InstallWasm(std::path::PathBuf),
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
    /// From another client's tab, its hint and its switch.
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
            Sort::Name => "Name",
            Sort::CpuNow => "Processor, last 10 s",
            Sort::Memory => "Memory",
            Sort::CpuTotal => "Processor, since start",
        }
    }
}

/// The orders the marketplace lists plugins in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarketSort {
    #[default]
    Name,
    Author,
    /// The fewest permissions first.
    Reach,
}

#[cfg(feature = "plugins")]
impl MarketSort {
    const ALL: [MarketSort; 3] = [MarketSort::Name, MarketSort::Author, MarketSort::Reach];

    /// What `layout.json` keeps.
    fn key(self) -> &'static str {
        match self {
            MarketSort::Name => "name",
            MarketSort::Author => "author",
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
            MarketSort::Author => "Author",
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

/// The Installed tab's search field, which Ctrl+F focuses on that tab.
#[cfg(feature = "plugins")]
pub const INSTALLED_SEARCH: &str = "plugin-installed-search";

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

/// The icons the marketplace's rows and cards show, while its tab is open
/// and its catalog is read: the matches of the chip and the search, so a
/// search that narrows the list lets go of the rest's.
#[cfg(feature = "plugins")]
pub fn marketplace_pictures(app: &crate::app::App) -> Vec<String> {
    let Some(settings) = app.win.settings.get() else {
        return Vec::new();
    };
    if settings.section() != crate::settings::Section::Plugins
        || settings.plugins.tab != Tab::Marketplace
        || settings.plugins.open.is_some()
    {
        return Vec::new();
    }
    let view = settings.plugins.view(&app.client.app);
    let Catalog::Ready(listings) = &view.catalog else {
        return Vec::new();
    };
    matching_listings(
        listings,
        &app.layout.plugin_market_tags,
        &settings.plugins.query,
        MarketSort::of(&app.layout.plugin_market_sort),
    )
    .into_iter()
    .filter_map(|listing| listing.icon.clone())
    .collect()
}

/// Whether Ctrl+F belongs to the Installed tab's search: Settings is open on
/// Plugins, on that tab, with no plugin's own page open.
#[cfg(feature = "plugins")]
pub fn searches_installed(settings: &Settings) -> bool {
    settings.section() == crate::settings::Section::Plugins
        && settings.plugins.tab == Tab::Installed
        && settings.plugins.open.is_none()
}

#[cfg(feature = "plugins")]
fn plugin_message(event: PluginEvent) -> Message {
    crate::app::settings(Event::Plugin(event))
}

/// The system pickers Advanced opens. Their answers come back as ordinary
/// plugin events, so choosing and cancelling need no state in the page.
#[cfg(feature = "plugins")]
pub(in crate::settings) fn plugin_dialog(event: &PluginEvent) -> Option<Task<Message>> {
    match event {
        PluginEvent::ChooseWasm => Some(Task::perform(
            async {
                rfd::AsyncFileDialog::new()
                    .set_title("Install a plugin")
                    .add_filter("WebAssembly plugins", &["wasm"])
                    .pick_file()
                    .await
                    .map(|file| file.path().to_owned())
            },
            |path| match path {
                Some(path) => plugin_message(PluginEvent::InstallWasm(path)),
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

/// The powerful capabilities among a plugin's, by their names.
#[cfg(feature = "plugins")]
fn powerful_of(capabilities: &[String]) -> Vec<yapfast_plugin_api::capability::Capability> {
    capabilities
        .iter()
        .filter_map(|name| {
            serde_json::from_value::<yapfast_plugin_api::capability::Capability>(
                serde_json::Value::String(name.clone()),
            )
            .ok()
        })
        .filter(|capability| capability.asks_first())
        .collect()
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
            let selected = self.plugins.open.clone();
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
                            cx.layout.plugin_turn_on_installed,
                        ));
                    } else {
                        self.plugins.leave_picking();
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
                    // Found once, the hint on Installed has done its job.
                    if tab == Tab::FromClient && !cx.layout.plugin_bring_hint_closed {
                        cx.layout.plugin_bring_hint_closed = true;
                        cx.keep("plugin_bring_hint_closed", true);
                    }
                    // Matching their plugins needs the marketplace too.
                    if matches!(tab, Tab::Marketplace | Tab::FromClient) && !self.plugins.asked {
                        self.plugins.asked = true;
                        cx.plugin_request(Request::LoadCatalog);
                    }
                }
                PluginEvent::Search(text) => {
                    self.plugins.search = text.clone();
                    self.plugins.query = text;
                }
                PluginEvent::SearchInstalled(text) => self.plugins.installed_search = text,
                PluginEvent::Tag(tag) => {
                    if !cx.layout.plugin_market_tags.remove(&tag) {
                        cx.layout.plugin_market_tags.insert(tag);
                    }
                    cx.keep("plugin_market_tags", &cx.layout.plugin_market_tags);
                }
                PluginEvent::ClearTags => {
                    cx.layout.plugin_market_tags.clear();
                    cx.keep("plugin_market_tags", &cx.layout.plugin_market_tags);
                    self.plugins.dropdown = None;
                }
                PluginEvent::SortMarket(sort) => {
                    self.plugins.dropdown = None;
                    sort.key().clone_into(&mut cx.layout.plugin_market_sort);
                    cx.keep("plugin_market_sort", sort.key());
                }
                PluginEvent::MarketView(cards) => {
                    cx.layout.plugin_market_cards = cards;
                    cx.keep("plugin_market_cards", cards);
                }
                PluginEvent::Url(text) => self.plugins.url = text,
                PluginEvent::Open(id) => {
                    self.plugins.found = None;
                    self.plugins.custom = false;
                    self.plugins.resetting = false;
                    self.plugins.open = Some(id);
                    self.plugins.drafts.clear();
                    self.plugins.local = Default::default();
                    self.plugins.dropdown = None;
                }
                PluginEvent::Back => {
                    self.plugins.found = None;
                    self.plugins.custom = false;
                    self.plugins.resetting = false;
                    self.plugins.open = None;
                    self.plugins.uninstalling = None;
                    self.plugins.drafts.clear();
                    self.plugins.local = Default::default();
                    self.plugins.dropdown = None;
                    self.plugins.form = None;
                    self.plugins.trees.clear();
                }
                PluginEvent::Dropdown(which) => self.plugins.dropdown = which,
                PluginEvent::Draft { at, text } => {
                    self.plugins.drafts.insert(at, text);
                }
                PluginEvent::Colour { key, text } => {
                    let whole = text.is_empty() || settings::colour_code(text.trim());
                    self.plugins.drafts.insert(key.clone(), text.clone());
                    if whole {
                        self.edit(
                            cx,
                            selected.as_deref(),
                            Some(Edit::Set {
                                key,
                                value: Input::Text(text),
                            }),
                        );
                    }
                }
                PluginEvent::Submit(at) => {
                    // The typed text becomes the value; the draft goes so the
                    // field shows what the runtime settles on.
                    if let Some(text) = self.plugins.drafts.remove(&at) {
                        self.edit(cx, selected.as_deref(), submit_edit(&at, text));
                    }
                }
                PluginEvent::Set { key, value } => {
                    if let Some(kind) = self.kind_of(&key) {
                        let input = input_of(&kind, &value);
                        self.plugins.drafts.remove(&key);
                        self.edit(
                            cx,
                            selected.as_deref(),
                            Some(Edit::Set { key, value: input }),
                        );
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
                        let at = address(&key, Some((row, &field)));
                        self.plugins.drafts.remove(&at);
                        self.edit(
                            cx,
                            selected.as_deref(),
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
                    self.edit(cx, selected.as_deref(), Some(Edit::AddRow { key }));
                }
                PluginEvent::RemoveRow { key, row } => {
                    self.edit(cx, selected.as_deref(), Some(Edit::RemoveRow { key, row }));
                }
                PluginEvent::MoveRow { key, row, to } => {
                    if to >= 0 {
                        self.edit(
                            cx,
                            selected.as_deref(),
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
                    self.edit(cx, selected.as_deref(), Some(Edit::Reset));
                }
                PluginEvent::AskReset(asking) => self.plugins.resetting = asking,
                PluginEvent::OpenSettings(id) => {
                    self.plugins.open = Some(id.clone());
                    self.plugins.custom = true;
                    self.plugins.resetting = false;
                    self.plugins.drafts.clear();
                    self.plugins.local = Default::default();
                    self.plugins.dropdown = None;
                    // Opening its page wakes the plugin, which draws it.
                    cx.dispatch(yapfast_core::application::Action::PluginInput(
                        yapfast_core::plugins::Input::Widget {
                            plugin: id,
                            slot: yapfast_core::plugins::slots::Slot::SettingsPage,
                            id: OPENED.to_owned(),
                            value: String::new(),
                            subject: String::new(),
                        },
                    ));
                }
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
                PluginEvent::Act { key, act } => self.plugin_act(cx, selected, key, act),
                PluginEvent::Install(plugin) => cx.plugin_request(Request::Install { plugin }),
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
                    if self.plugins.tab == Tab::FromUrl
                        && matches!(cx.client.app.plugins_page().find, Find::Idle)
                    {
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
                    cx.layout.plugin_turn_on_installed = on;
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
                PluginEvent::ChooseWasm | PluginEvent::ChooseFolder => {}
                PluginEvent::InstallWasm(path) => {
                    cx.plugin_request(Request::InstallWasm(path));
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
                        self.plugins.open = None;
                        self.plugins.form = None;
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
                PluginEvent::SetMemoryBudget(mib) => {
                    cx.plugin_request(Request::SetMemoryBudget(mib));
                }
                PluginEvent::SortInstalled(sort) => {
                    self.plugins.dropdown = None;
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
                    self.plugins.dropdown = None;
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
                    self.plugins.dropdown = None;
                    cx.layout.plugin_menu_rows = Some(rows);
                    cx.keep("plugin_menu_rows", rows);
                }
                PluginEvent::SetToasts(setting) => {
                    use crate::plugin_toasts::Setting;
                    self.plugins.dropdown = None;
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
                    self.plugins.dropdown = None;
                    cx.layout.plugin_heavy_cpu = Some(percent);
                    cx.keep("plugin_heavy_cpu", percent);
                }
                PluginEvent::SetHeavyMemory(mib) => {
                    self.plugins.dropdown = None;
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
            Tab::Marketplace => match &view.catalog {
                Catalog::Ready(listings) => matching_listings(
                    listings,
                    &cx.layout.plugin_market_tags,
                    &self.plugins.query,
                    MarketSort::of(&cx.layout.plugin_market_sort),
                )
                .into_iter()
                .filter(|listing| pickable(&view, &listing.id))
                .map(|listing| listing.id.clone())
                .collect(),
                _ => Vec::new(),
            },
            Tab::Installed => {
                let matching: Vec<&Installed> = view
                    .installed
                    .iter()
                    .filter(|plugin| installed_matches(plugin, &self.plugins.installed_search))
                    .collect();
                let (on, off) = grouped(matching, Sort::of(&cx.layout.plugin_sort));
                on.into_iter()
                    .chain(off)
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
        if let Some(id) = self.s.plugins.open.clone() {
            if self.s.plugins.custom {
                return self.custom_page(&id);
            }
            return self.plugin_page(&id);
        }
        form::page(self.plugins_list())
    }

    #[cfg(feature = "plugins")]
    fn plugins_list(self) -> Vec<Element<'a, Message>> {
        let theme = self.cx.look.theme;
        let view = self.s.plugins.view(self.cx.app);
        let mut parts = vec![form::title(theme, "Plugins")];
        if let Some(line) = helper_line(theme, &view.helper) {
            parts.push(line);
        }
        parts.push(self.tabs());
        let tab = match self.s.plugins.tab {
            Tab::FromClient if self.cx.layout.plugin_bring_hidden => Tab::Installed,
            tab => tab,
        };
        match tab {
            Tab::Installed => {
                parts.extend(self.bring_hint(theme));
                parts.extend(self.plugin_installed_tab(theme, &view));
            }
            Tab::Marketplace => parts.extend(self.marketplace_tab(theme, &view)),
            Tab::FromUrl => parts.extend(self.url_tab(theme, &view.find)),
            Tab::FromClient => parts.extend(self.bring_tab(theme, &view)),
            Tab::Advanced => parts.extend(self.advanced(theme, &view.advanced)),
        }
        parts
    }

    #[cfg(feature = "plugins")]
    fn tabs(self) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let mut row = row![].spacing(4).align_y(Alignment::Center);
        for tab in Tab::ALL {
            if tab == Tab::FromClient && self.cx.layout.plugin_bring_hidden {
                continue;
            }
            let chosen = self.s.plugins.tab == tab;
            let ink = if chosen { theme.text } else { theme.muted };
            row = row.push(
                button(
                    container(text(tab.title()).size(14).font(BOLD).color(ink))
                        .padding([6, 10])
                        .style(move |_| {
                            if chosen {
                                crate::style::rounded(theme.raised, 6)
                            } else {
                                container::Style::default()
                            }
                        }),
                )
                .padding(0)
                .on_press(plugin_message(PluginEvent::Tab(tab)))
                .style(controls::ink_style(Color::TRANSPARENT, Color::TRANSPARENT)),
            );
        }
        // A narrow window puts the tabs that don't fit on a second line
        // rather than past the page's edge.
        row.wrap().vertical_spacing(4).into()
    }

    #[cfg(feature = "plugins")]
    fn plugin_installed_tab(self, theme: &Theme, view: &page::View) -> Vec<Element<'a, Message>> {
        if view.installed.is_empty() {
            return vec![form::note(
                theme,
                "No plugins are installed. A plugin adds to Yapfast's interface and \
                 to what it does, and installing one is asked about first.",
            )];
        }
        let look = self.cx.look;
        let query = self.s.plugins.installed_search.as_str();
        let matching: Vec<&Installed> = view
            .installed
            .iter()
            .filter(|plugin| installed_matches(plugin, query))
            .collect();
        let mut parts = vec![self.installed_search(theme)];
        parts.extend(safe::all_off_row(theme, view));
        let total = view.installed.len();
        let (cpu_mark, memory_mark) = self.heavy_marks();
        let heavy_count = view
            .installed
            .iter()
            .filter(|plugin| heavy(&plugin.usage, cpu_mark, memory_mark).is_some())
            .count();
        let counted = if query.trim().is_empty() {
            format!("{total} installed")
        } else {
            format!("{} of {total}", matching.len())
        };
        let counted = match heavy_count {
            0 => counted,
            heavy => format!("{counted} \u{b7} {heavy} heavy"),
        };
        if let Some(banner) = updates_banner(theme, &view.installed) {
            parts.push(banner);
        }
        let sort = Sort::of(&self.cx.layout.plugin_sort);
        let sorting = self.s.plugins.dropdown.as_deref() == Some("sort");
        let selecting = self.s.plugins.selecting;
        let mut line = row![container(form::note(theme, counted)).width(Length::Fill)]
            .spacing(8)
            .align_y(Alignment::Center);
        if selecting && !matching.is_empty() {
            line = line.push(
                controls::action(
                    theme,
                    format!("Select all shown ({})", matching.len()),
                    ActionKind::Plain,
                    Some(plugin_message(PluginEvent::PickShown)),
                )
                .small(),
            );
        }
        line = line.push(controls::action(
            theme,
            if selecting { "Done" } else { "Select" },
            if selecting {
                ActionKind::Primary
            } else {
                ActionKind::Plain
            },
            Some(plugin_message(PluginEvent::Select(!selecting))),
        ));
        parts.push(
            line.push(text("Sort by").size(13).color(theme.muted))
                .push(
                    form::dropdown(
                        Sort::ALL
                            .iter()
                            .map(|sort| sort.label().to_owned())
                            .collect(),
                        Sort::ALL.iter().position(|each| *each == sort),
                        sorting,
                        plugin_message(PluginEvent::Dropdown(if sorting {
                            None
                        } else {
                            Some("sort".to_owned())
                        })),
                        |index| {
                            plugin_message(PluginEvent::SortInstalled(
                                Sort::ALL.get(index).copied().unwrap_or_default(),
                            ))
                        },
                    )
                    .width(Length::Fixed(SELECT_WIDTH))
                    .view(look),
                )
                .into(),
        );
        if matching.is_empty() {
            parts.push(list_card(
                theme,
                vec![
                    column![
                        text("No plugins match").size(15).font(BOLD).color(theme.text),
                        form::note(
                            theme,
                            format!(
                                "Nothing installed has \u{201c}{}\u{201d} in its name, description or id.",
                                query.trim()
                            ),
                        ),
                        controls::action(
                            theme,
                            "Clear the search",
                            ActionKind::Plain,
                            Some(plugin_message(PluginEvent::SearchInstalled(String::new()))),
                        ),
                    ]
                    .spacing(8)
                    .into(),
                ],
            ));
            return parts;
        }
        let slots = self.cx.state.plugin_slots.as_deref();
        let showing = self.cx.state.plugin_activity.as_ref();
        let row_of = |plugin: &Installed| -> Element<'a, Message> {
            let page = !plugin.settings.schema.settings.is_empty()
                || slots.is_some_and(|slots| {
                    slots
                        .drawn_by(&plugin.id, yapfast_core::plugins::slots::Slot::SettingsPage)
                        .is_some()
                });
            let row = installed_row(
                look,
                plugin,
                page,
                heavy(&plugin.usage, cpu_mark, memory_mark),
            );
            let row: Element<'a, Message> = if selecting {
                let ticked = self.s.plugins.picked.contains(&plugin.id);
                iced::widget::row![
                    button(look.checkbox(ticked, false))
                        .padding(iced::Padding {
                            top: 1.0,
                            ..iced::Padding::ZERO
                        })
                        .on_press(plugin_message(PluginEvent::Pick(plugin.id.clone())))
                        .style(controls::ink_style(Color::TRANSPARENT, Color::TRANSPARENT)),
                    container(row).width(Length::Fill),
                ]
                .spacing(12)
                .align_y(Alignment::Start)
                .into()
            } else {
                row
            };
            // The activity a plugin shows on the profile, which everyone
            // sees, is said under it here, where it can be turned off.
            match showing.filter(|shown| shown.plugin.as_str() == plugin.id) {
                Some(shown) => column![
                    row,
                    form::note(
                        theme,
                        format!("Showing \"{}\" as your activity on Discord", shown.name),
                    )
                ]
                .spacing(4)
                .into(),
                None => row,
            }
        };
        // Plugins that are on come first, under their own heading; the rest
        // follow in their own group.
        let (on, off) = grouped(matching, sort);
        for (heading, group) in [("TURNED ON", on), ("TURNED OFF", off)] {
            if group.is_empty() {
                continue;
            }
            parts.push(form::heading(
                theme,
                format!("{heading} \u{b7} {}", group.len()),
            ));
            parts.push(list_card(theme, group.into_iter().map(row_of).collect()));
        }
        parts
    }

    /// The Installed tab's search field, and the Marketplace's: a magnifier
    /// at its right while it's empty, a button that clears it once something
    /// is typed. Ctrl+F on the Installed tab puts the keys in its field.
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
            look.glyph(crate::pictures::Icon::Search, 18, theme.muted)
                .into()
        } else {
            look.icon_button(
                crate::pictures::Icon::X,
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

    /// The Installed tab's search field.
    #[cfg(feature = "plugins")]
    fn installed_search(self, theme: &Theme) -> Element<'a, Message> {
        self.search_box(
            theme,
            INSTALLED_SEARCH,
            "Search installed plugins",
            &self.s.plugins.installed_search,
            PluginEvent::SearchInstalled,
        )
    }

    #[cfg(feature = "plugins")]
    fn marketplace_tab(self, theme: &'a Theme, view: &page::View) -> Vec<Element<'a, Message>> {
        let cards = self.cx.layout.plugin_market_cards;
        let look = self.cx.look;
        let search = self.search_box(
            theme,
            "plugin-market-search",
            "Search the marketplace",
            &self.s.plugins.search,
            PluginEvent::Search,
        );
        let selecting = self.s.plugins.selecting;
        let mut parts = vec![
            row![
                container(search).width(Length::Fill),
                controls::action(
                    theme,
                    if selecting { "Done" } else { "Select" },
                    if selecting {
                        ActionKind::Primary
                    } else {
                        ActionKind::Plain
                    },
                    Some(plugin_message(PluginEvent::Select(!selecting))),
                ),
                theme_kit::view_toggle(
                    theme,
                    cards,
                    plugin_message(PluginEvent::MarketView(false)),
                    plugin_message(PluginEvent::MarketView(true)),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        ];
        match &view.catalog {
            Catalog::Unloaded | Catalog::Loading => {
                parts.push(form::note(theme, "Reading the marketplace..."));
            }
            Catalog::Failed(error) => {
                parts.push(form::note(
                    theme,
                    format!("The marketplace couldn't be read: {error}"),
                ));
            }
            Catalog::Ready(listings) => {
                let layout = self.cx.layout;
                let sort = MarketSort::of(&layout.plugin_market_sort);
                let matching = matching_listings(
                    listings,
                    &layout.plugin_market_tags,
                    &self.s.plugins.query,
                    sort,
                );
                parts.push(self.market_bar(theme, listings, matching.len(), view));
                if matching.is_empty() {
                    parts.push(form::note(theme, "No plugin in the marketplace matches."));
                } else if cards {
                    let tiles = self.tiles(&matching, view);
                    parts.push(
                        iced::widget::responsive(move |size| {
                            let at = card_columns(size.width);
                            let words = card_words(size.width);
                            let mut grid = column![].spacing(CARD_GAP);
                            for line in tiles.chunks(at) {
                                let mut across = row![].spacing(CARD_GAP);
                                for tile in line {
                                    across = across.push(
                                        container(tile.card(look, words))
                                            .width(Length::FillPortion(1)),
                                    );
                                }
                                for _ in line.len()..at {
                                    across =
                                        across.push(Space::new().width(Length::FillPortion(1)));
                                }
                                grid = grid.push(across);
                            }
                            grid.into()
                        })
                        .height(Length::Shrink)
                        .into(),
                    );
                } else {
                    let rows: Vec<Element<'a, Message>> = self
                        .tiles(&matching, view)
                        .iter()
                        .map(|tile| tile.row(look))
                        .collect();
                    parts.push(list_card_padded(theme, rows, ROW_PAD));
                }
            }
        }
        parts
    }

    /// The line over the marketplace's list, as the Installed tab's: how many
    /// show, then what narrows and orders them in the same dropdowns.
    #[cfg(feature = "plugins")]
    fn market_bar(
        self,
        theme: &Theme,
        listings: &[Listing],
        shown: usize,
        view: &page::View,
    ) -> Element<'a, Message> {
        let look = self.cx.look;
        let layout = self.cx.layout;
        let total = listings
            .iter()
            .filter(|listing| listing.kind == page::Kind::Plugin)
            .count();
        let counted = if shown == total {
            format!("{total} plugins")
        } else {
            format!("{shown} of {total}")
        };
        let tags = tags_of(listings);
        let on = &layout.plugin_market_tags;
        let ordered = tags_in_order(&tags, on);
        let mut options: Vec<String> = Vec::new();
        let mut ticks: Vec<Option<bool>> = Vec::new();
        let mut keys: Vec<Option<String>> = Vec::new();
        let lit = ordered.iter().filter(|tag| on.contains(&tag.key)).count();
        if lit > 0 {
            options.push("Clear".to_owned());
            ticks.push(None);
            keys.push(None);
        }
        for tag in &ordered {
            options.push(format!("{} ({})", tag.label, tag.count));
            ticks.push(Some(on.contains(&tag.key)));
            keys.push(Some(tag.key.clone()));
        }
        let tagging = self.s.plugins.dropdown.as_deref() == Some("tags");
        let tag_toggle = plugin_message(PluginEvent::Dropdown(if tagging {
            None
        } else {
            Some("tags".to_owned())
        }));
        let tags_button =
            form::dropdown(options, None, tagging, tag_toggle, move |index| match keys
                .get(index)
                .cloned()
                .flatten()
            {
                Some(key) => plugin_message(PluginEvent::Tag(key)),
                None => plugin_message(PluginEvent::ClearTags),
            })
            .ticks(ticks)
            .label(if lit > 0 {
                format!("Tags \u{b7} {lit}")
            } else {
                "Tags".to_owned()
            })
            .width(Length::Fixed(TAGS_WIDTH))
            .view(look);
        let sort = MarketSort::of(&layout.plugin_market_sort);
        let sorting = self.s.plugins.dropdown.as_deref() == Some("market-sort");
        let pickable_shown = self
            .s
            .plugins
            .selecting
            .then(|| {
                matching_listings(
                    listings,
                    on,
                    &self.s.plugins.query,
                    MarketSort::of(&layout.plugin_market_sort),
                )
                .into_iter()
                .filter(|listing| pickable(view, &listing.id))
                .count()
            })
            .filter(|count| *count > 0);
        let mut line = row![container(form::note(theme, counted)).width(Length::Fill)]
            .spacing(8)
            .align_y(Alignment::Center);
        if let Some(count) = pickable_shown {
            line = line.push(
                controls::action(
                    theme,
                    format!("Select all shown ({count})"),
                    ActionKind::Plain,
                    Some(plugin_message(PluginEvent::PickShown)),
                )
                .small(),
            );
        }
        line.push(tags_button)
            .push(text("Sort by").size(13).color(theme.muted))
            .push(
                form::dropdown(
                    MarketSort::ALL
                        .iter()
                        .map(|sort| sort.label().to_owned())
                        .collect(),
                    MarketSort::ALL.iter().position(|each| *each == sort),
                    sorting,
                    plugin_message(PluginEvent::Dropdown(if sorting {
                        None
                    } else {
                        Some("market-sort".to_owned())
                    })),
                    |index| {
                        plugin_message(PluginEvent::SortMarket(
                            MarketSort::ALL.get(index).copied().unwrap_or_default(),
                        ))
                    },
                )
                .width(Length::Fixed(SORT_WIDTH))
                .view(look),
            )
            .into()
    }

    /// The listings shown, each with what its row or card draws: its icon
    /// decoded where the window has it.
    #[cfg(feature = "plugins")]
    fn tiles(self, listings: &[&Listing], view: &page::View) -> Vec<Tile> {
        listings
            .iter()
            .map(|listing| Tile {
                id: listing.id.clone(),
                name: listing.name.clone(),
                byline: byline(listing),
                description: listing.description.trim().to_owned(),
                icon: listing
                    .icon
                    .as_deref()
                    .and_then(|url| self.cx.picture(url, ICON, ICON, true)),
                installed: view.plugin(&listing.id).is_some(),
                enabled: view
                    .plugin(&listing.id)
                    .is_some_and(|plugin| plugin.enabled),
                progress: view.progress.get(&listing.id).cloned(),
                selecting: self.s.plugins.selecting,
                picking: self
                    .s
                    .plugins
                    .selecting
                    .then(|| pickable(view, &listing.id))
                    .filter(|can| *can)
                    .map(|_| self.s.plugins.picked.contains(&listing.id)),
                update: view.plugin(&listing.id).and_then(|plugin| {
                    plugin
                        .update
                        .as_ref()
                        .map(|update| update_target(&plugin.version, update))
                }),
                capabilities: listing.capabilities.clone(),
                network: listing.network.clone(),
            })
            .collect()
    }

    #[cfg(feature = "plugins")]
    fn url_tab(self, theme: &Theme, find: &Find) -> Vec<Element<'a, Message>> {
        let mut parts = vec![
            form::note(
                theme,
                "Paste a git URL. Yapfast fetches it, checks what it asks for and \
                 shows you before anything is stored or run.",
            ),
            row![
                form::field(theme, "plugin-url", "https://…", &self.s.plugins.url)
                    .on_input(|text| plugin_message(PluginEvent::Url(text)))
                    .on_submit(plugin_message(PluginEvent::Find)),
                controls::action(
                    theme,
                    "Fetch",
                    ActionKind::Primary,
                    (!self.s.plugins.url.trim().is_empty())
                        .then(|| plugin_message(PluginEvent::Find)),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        ];
        parts.extend(find_status(theme, find));
        parts
    }

    /// How many plugins' rows a menu shows before More from plugins, and the
    /// rows pinned to show whatever the count (a right click on a plugin's
    /// row in a menu pins it), each with Unpin.
    #[cfg(feature = "plugins")]
    fn menu_rows_settings(self, theme: &Theme) -> Vec<Element<'a, Message>> {
        const COUNTS: [u32; 6] = [3, 4, 6, 8, 12, 0];
        let look = self.cx.look;
        let shown = self
            .cx
            .layout
            .plugin_menu_rows
            .unwrap_or(crate::menus::PLUGIN_ROWS);
        let chosen = self.s.plugins.dropdown.as_deref() == Some("menu-rows");
        let mut parts = vec![list_row(
            labelled(
                theme,
                "Plugin rows in a menu",
                "Past this many, plugins' rows fold under More from plugins. Right-click a \
                 plugin's row in a menu to pin it so it always shows.",
            ),
            Some(
                form::dropdown(
                    COUNTS
                        .iter()
                        .map(|count| {
                            if *count == 0 {
                                "All".to_owned()
                            } else {
                                count.to_string()
                            }
                        })
                        .collect(),
                    COUNTS.iter().position(|count| *count == shown),
                    chosen,
                    plugin_message(PluginEvent::Dropdown(if chosen {
                        None
                    } else {
                        Some("menu-rows".to_owned())
                    })),
                    move |index| {
                        plugin_message(PluginEvent::SetMenuRows(
                            COUNTS.get(index).copied().unwrap_or(shown),
                        ))
                    },
                )
                .width(Length::Fixed(ACTIONS))
                .view(look),
            ),
        )];
        for key in &self.cx.layout.plugin_menu_pins {
            let (plugin, words) = key.split_once('\u{1f}').unwrap_or(("", key.as_str()));
            parts.push(list_row(
                labelled(theme, words, plugin),
                Some(
                    controls::action(
                        theme,
                        "Unpin",
                        controls::Kind::Ghost,
                        Some(plugin_message(PluginEvent::Unpin(key.clone()))),
                    )
                    .small()
                    .into(),
                ),
            ));
        }
        parts
    }

    /// Where plugins' toasts stack, which is on top, how many show at once
    /// and how long each stays.
    #[cfg(feature = "plugins")]
    fn toast_settings(self, theme: &Theme) -> Vec<Element<'a, Message>> {
        use crate::plugin_toasts::{Corner, MOST, MOST_CHOICES, SECONDS, SECONDS_CHOICES, Setting};
        let look = self.cx.look;
        let layout = self.cx.layout;
        let open = self.s.plugins.dropdown.as_deref();
        let pick = |id: &'static str,
                    title: &'static str,
                    about: &'static str,
                    labels: Vec<String>,
                    chosen: Option<usize>,
                    choose: Box<dyn Fn(usize) -> Setting>| {
            let shown = open == Some(id);
            list_row(
                labelled(theme, title, about),
                Some(
                    form::dropdown(
                        labels,
                        chosen,
                        shown,
                        plugin_message(PluginEvent::Dropdown(if shown {
                            None
                        } else {
                            Some(id.to_owned())
                        })),
                        move |index| plugin_message(PluginEvent::SetToasts(choose(index))),
                    )
                    .width(Length::Fixed(ACTIONS))
                    .view(look),
                ),
            )
        };
        let corner = layout
            .plugin_toast_corner
            .as_deref()
            .map(Corner::from_id)
            .unwrap_or_default();
        const ORDERS: [Option<bool>; 3] = [None, Some(true), Some(false)];
        let most = layout.plugin_toast_most.unwrap_or(MOST);
        let seconds = layout.plugin_toast_seconds.unwrap_or(SECONDS);
        vec![
            pick(
                "toast-corner",
                "Where toasts show",
                "Plugins' toasts float in this corner of the window, over it.",
                Corner::ALL
                    .iter()
                    .map(|corner| corner.label().to_owned())
                    .collect(),
                Corner::ALL.iter().position(|one| *one == corner),
                Box::new(|index| {
                    Setting::Corner(Corner::ALL.get(index).copied().unwrap_or_default())
                }),
            ),
            pick(
                "toast-order",
                "Newest toast",
                "Where a new toast joins the stack.",
                vec![
                    "Nearest the edge".to_owned(),
                    "On top".to_owned(),
                    "At the bottom".to_owned(),
                ],
                ORDERS
                    .iter()
                    .position(|order| *order == layout.plugin_toast_newest_on_top),
                Box::new(|index| Setting::NewestOnTop(ORDERS.get(index).copied().flatten())),
            ),
            pick(
                "toast-most",
                "Toasts at once",
                "Past this many, the rest wait under a \"+N more\" chip.",
                MOST_CHOICES.iter().map(u32::to_string).collect(),
                MOST_CHOICES.iter().position(|count| *count == most),
                Box::new(move |index| {
                    Setting::Most(MOST_CHOICES.get(index).copied().unwrap_or(most))
                }),
            ),
            pick(
                "toast-time",
                "Each toast stays",
                "Pointing at the toasts holds them. A plugin may ask for its own time.",
                SECONDS_CHOICES
                    .iter()
                    .map(|seconds| {
                        if *seconds == 0 {
                            "Until closed".to_owned()
                        } else {
                            format!("{seconds} seconds")
                        }
                    })
                    .collect(),
                SECONDS_CHOICES.iter().position(|one| *one == seconds),
                Box::new(move |index| {
                    Setting::Seconds(SECONDS_CHOICES.get(index).copied().unwrap_or(seconds))
                }),
            ),
        ]
    }

    #[cfg(feature = "plugins")]
    fn advanced(self, theme: &Theme, advanced: &Advanced) -> Vec<Element<'a, Message>> {
        let look = self.cx.look;
        let budgets = page::MEMORY_BUDGETS;
        let budget = advanced.memory_budget;
        let idle_minutes = advanced.idle_minutes;
        let current = budgets.iter().position(|&mib| mib == budget);
        let chosen = self.s.plugins.dropdown.as_deref() == Some("budget");
        let budget_row = list_row(
            labelled(
                theme,
                "Memory budget",
                "The most plugins may hold together; the least recently used idle one goes first.",
            ),
            Some(
                form::dropdown(
                    budgets.iter().map(|mib| format!("{mib} MiB")).collect(),
                    current,
                    chosen,
                    plugin_message(PluginEvent::Dropdown(if chosen {
                        None
                    } else {
                        Some("budget".to_owned())
                    })),
                    move |index| {
                        plugin_message(PluginEvent::SetMemoryBudget(
                            budgets.get(index).copied().unwrap_or(budget),
                        ))
                    },
                )
                .width(Length::Fixed(ACTIONS))
                .view(look),
            ),
        );
        let idle = page::IDLE_MINUTES;
        let current = idle.iter().position(|&minutes| minutes == idle_minutes);
        let chosen = self.s.plugins.dropdown.as_deref() == Some("idle");
        let idle_row = list_row(
            labelled(
                theme,
                "Idle eviction",
                "How long a plugin may go without a call before it is put away until it's needed.",
            ),
            Some(
                form::dropdown(
                    idle.iter()
                        .map(|minutes| format!("{minutes} min"))
                        .collect(),
                    current,
                    chosen,
                    plugin_message(PluginEvent::Dropdown(if chosen {
                        None
                    } else {
                        Some("idle".to_owned())
                    })),
                    move |index| {
                        plugin_message(PluginEvent::SetIdleMinutes(
                            idle.get(index).copied().unwrap_or(idle_minutes),
                        ))
                    },
                )
                .width(Length::Fixed(ACTIONS))
                .view(look),
            ),
        );
        let mut runtime = Vec::new();
        if advanced.sandbox_unavailable {
            runtime.push(form::note(
                theme,
                "The plugin helper can't apply the operating system's sandbox here, \
                 so plugins run under wasmtime's alone.",
            ));
        }
        runtime.extend([budget_row, idle_row]);
        let (cpu_mark, memory_mark) = self.heavy_marks();
        let mark = |steps: &'static [u32; 7],
                    current: u32,
                    key: &'static str,
                    label: &'static str,
                    what: &'static str,
                    unit: &'static str,
                    set: fn(u32) -> PluginEvent| {
            let chosen = self.s.plugins.dropdown.as_deref() == Some(key);
            list_row(
                labelled(theme, label, what),
                Some(
                    form::dropdown(
                        steps
                            .iter()
                            .map(|step| {
                                if *step == u32::MAX {
                                    "Never".to_owned()
                                } else {
                                    format!("{step}{unit}")
                                }
                            })
                            .collect(),
                        steps.iter().position(|step| *step == current),
                        chosen,
                        plugin_message(PluginEvent::Dropdown(if chosen {
                            None
                        } else {
                            Some(key.to_owned())
                        })),
                        move |index| {
                            plugin_message(set(steps.get(index).copied().unwrap_or(current)))
                        },
                    )
                    .width(Length::Fixed(ACTIONS))
                    .view(look),
                ),
            )
        };
        let heavy_rows = vec![
            mark(
                &HEAVY_CPU,
                cpu_mark,
                "heavy-cpu",
                "Heavy on the processor",
                "A plugin whose code took more than this share of one core over the last 10 seconds is marked heavy.",
                "%",
                PluginEvent::SetHeavyCpu,
            ),
            mark(
                &HEAVY_MEMORY,
                memory_mark,
                "heavy-memory",
                "Heavy on memory",
                "A plugin holding more memory than this is marked heavy.",
                " MiB",
                PluginEvent::SetHeavyMemory,
            ),
        ];
        vec![
            section(
                theme,
                "LOCAL PLUGINS",
                [
                    form::note(
                        theme,
                        "Install a plugin from its .wasm file, or choose a plugin repository \
                         for development. A plugin installed from a file starts turned off; \
                         a development folder runs and reloads when its manifest or plugin \
                         changes.",
                    ),
                    row![
                        controls::action(
                            theme,
                            "Install a plugin",
                            ActionKind::Primary,
                            Some(plugin_message(PluginEvent::ChooseWasm)),
                        ),
                        controls::action(
                            theme,
                            "Load development folder",
                            ActionKind::Plain,
                            Some(plugin_message(PluginEvent::ChooseFolder)),
                        ),
                    ]
                    .spacing(form::TIGHT)
                    .wrap()
                    .vertical_spacing(form::TIGHT)
                    .into(),
                ],
            ),
            section(
                theme,
                "POWERFUL PLUGINS",
                [
                    form::switch(
                        "Allow powerful plugins",
                        advanced.powerful,
                        Some(plugin_message(PluginEvent::SetPowerful(!advanced.powerful))),
                    )
                    .description(
                        "Lets a plugin you allowed read a folder or your files, reach any \
                         website, serve apps on this computer, open raw connections, or send \
                         as you without a keystroke. Each still asks you the first time.",
                    )
                    .view(look),
                    form::note_in(
                        "Only turn this on for plugins whose authors you trust.",
                        theme.danger,
                    ),
                ],
            ),
            section(
                theme,
                "INSTALLING",
                [
                    form::switch(
                        "Skip the review for plugins that ask for nothing risky",
                        self.cx.layout.plugin_skip_review,
                        Some(plugin_message(PluginEvent::SetSkipReview(
                            !self.cx.layout.plugin_skip_review,
                        ))),
                    )
                    .description(
                        "A marketplace plugin that can't read your messages, send, reach the \
                     network, touch your files or ask for a powerful permission installs on \
                     the click, with a note that it did. Anything else is still reviewed \
                     first, and so is every update that asks for more.",
                    )
                    .view(look),
                    form::switch(
                        "Turn plugins on when installed",
                        self.cx.layout.plugin_turn_on_installed,
                        Some(plugin_message(PluginEvent::SetTurnOnInstalled(
                            !self.cx.layout.plugin_turn_on_installed,
                        ))),
                    )
                    .description(
                        "A plugin installed from the marketplace or a web address starts \
                         running as soon as it is installed. The review comes first as \
                         always, and each permission still asks the first time it is used. \
                         An update never turns a plugin on.",
                    )
                    .view(look),
                ],
            ),
            section(
                theme,
                "LOOK",
                [form::switch(
                    "Name the plugin over what it draws",
                    self.cx.layout.plugin_credits,
                    Some(plugin_message(PluginEvent::SetCredits(
                        !self.cx.layout.plugin_credits,
                    ))),
                )
                .description(
                    "A small line with the plugin's name over its cards under messages, its \
                     notices, dialogs and picker tabs, and under words it styled. Off, they \
                     look as Yapfast's own, and pointing at one names its plugin.",
                )
                .view(look)]
                .into_iter()
                .chain(self.menu_rows_settings(theme)),
            ),
            section(theme, "TOASTS", self.toast_settings(theme)),
            section(
                theme,
                "DEVELOPER",
                [form::switch(
                    "Plugin devtools",
                    self.cx.layout.plugin_devtools,
                    Some(plugin_message(PluginEvent::SetDevtools(
                        !self.cx.layout.plugin_devtools,
                    ))),
                )
                .description(
                    "Each plugin's page shows its console, the slots it draws in, the \
                     calls it makes with their timing and size, its processor time \
                     and Reload. Nothing is recorded while this is off.",
                )
                .view(look)],
            ),
            section(theme, "RUNTIME", [list_card(theme, runtime)]),
            section(theme, "SANDBOX CHECK", self.sandbox_check(theme, advanced)),
            section(theme, "HEAVY PLUGINS", [list_card(theme, heavy_rows)]),
            section(theme, "DISCORD RATE LIMITS", {
                let on = self.cx.layout.plugin_rate_warnings != Some(false);
                [form::switch(
                    "Warn when a plugin nears Discord's limits",
                    on,
                    Some(plugin_message(PluginEvent::SetRateWarnings(!on))),
                )
                .description(
                    "A warning over the conversation when a plugin's Discord requests come close \
                     to a rate limit, reach it or are refused. Nothing is held back: Discord's limits \
                     pace the plugin either way. Its page lists the routes.",
                )
                .view(look)]
            }),
            self.bring_switch(),
        ]
    }

    /// One plugin's own page: what it is, what it may do, what it did, and
    /// its settings.
    #[cfg(feature = "plugins")]
    fn plugin_page(self, id: &str) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let view = self.s.plugins.view(self.cx.app);
        let Some(plugin) = view.plugin(id) else {
            return form::page([form::note(theme, "That plugin isn't installed.")]);
        };
        let mut parts: Vec<Element<'a, Message>> = vec![self.page_head(
            theme,
            plugin.name.clone(),
            format!("{} \u{b7} {}", plugin.version, installed_from(plugin)),
        )];
        if !plugin.description.is_empty() {
            parts.push(
                text(plugin.description.clone())
                    .size(14)
                    .color(theme.secondary)
                    .width(Length::Fill)
                    .into(),
            );
        }
        if let Some(actions) = self.plugin_actions(theme, plugin) {
            parts.push(actions);
        }
        parts.push(self.usage_section(theme, plugin));
        parts.push(self.places_section(theme, plugin));
        if let Some(rates) = self.rates_section(theme, plugin) {
            parts.push(rates);
        }
        if !plugin.capabilities.is_empty() || !plugin.grants.is_empty() {
            // The hosts it declared and those allowed in the popup are here
            // too, each with its Revoke, so "Don't ask again" can be taken back.
            let lines = plugin
                .permission_lines()
                .into_iter()
                .map(|line| permission_row(theme, plugin, line))
                .collect::<Vec<_>>();
            parts.push(section(theme, "PERMISSIONS", [list_card(theme, lines)]));
        }
        // A local endpoint shows where it listens and the token an app sends,
        // which is what a person pastes into Claude or another local app.
        if let Some(endpoint) = yapfast_plugin_api::PluginId::parse(id)
            .ok()
            .and_then(|plugin_id| {
                self.cx
                    .app
                    .state
                    .plugins
                    .as_ref()
                    .and_then(|plugins| plugins.endpoint(&plugin_id))
            })
        {
            parts.push(section(
                theme,
                "LOCAL ENDPOINT",
                [list_card(
                    theme,
                    vec![list_row(
                        column![
                            text(format!(
                                "Listening on http://127.0.0.1:{}/ for apps on this computer only",
                                endpoint.port
                            ))
                            .size(14)
                            .color(theme.text),
                            form::note(
                                theme,
                                "Apps send the token as Authorization: Bearer <token>.",
                            ),
                        ]
                        .spacing(4),
                        Some(
                            controls::action(
                                theme,
                                "Copy token",
                                ActionKind::Plain,
                                Some(plugin_message(PluginEvent::CopyToken(endpoint.token))),
                            )
                            .small()
                            .into(),
                        ),
                    )],
                )],
            ));
        }
        if !plugin.log.is_empty() {
            let lines: Vec<Element<'a, Message>> = plugin
                .log
                .iter()
                .rev()
                .take(20)
                .map(|line| {
                    let ink = if line.error {
                        theme.danger
                    } else {
                        theme.muted
                    };
                    text(format!("{} {}", line.at, line.text))
                        .size(12)
                        .color(ink)
                        .width(Length::Fill)
                        .into()
                })
                .collect();
            let height = if lines.len() > 8 {
                Length::Fixed(200.0)
            } else {
                Length::Shrink
            };
            parts.push(section(
                theme,
                "RECENT LOG",
                [form::card(
                    theme,
                    scrollable(form::group(lines)).height(height),
                )],
            ));
        }
        if let Some(refusal) = refused_settings(theme, plugin) {
            parts.push(refusal);
        }
        parts.extend(self.sounds(theme, plugin));
        parts.extend(self.looks(theme, plugin));
        if self.cx.layout.plugin_devtools {
            parts.extend(self.devtools(theme, plugin));
        }
        parts.extend(self.settings_form(theme));
        parts.push(self.remove_section(theme, plugin));
        form::page(parts)
    }

    /// Advanced's Sandbox check: a button that shows what the plugin helper
    /// reported of its operating-system sandbox, and one that copies it to send
    /// to whoever asked for it.
    #[cfg(feature = "plugins")]
    fn sandbox_check(self, theme: &Theme, advanced: &Advanced) -> Vec<Element<'a, Message>> {
        let open = self.s.plugins.sandbox_check;
        let report = advanced.sandbox_report.clone();
        let known = !report.is_empty();
        let mut parts: Vec<Element<'a, Message>> = vec![
            form::note(
                theme,
                "What the plugin helper said it confined itself with when it started. \
                 Copy it to send to someone who asked.",
            ),
            row![
                controls::action(
                    theme,
                    if open {
                        "Hide the sandbox check"
                    } else {
                        "Sandbox check"
                    },
                    if open {
                        ActionKind::Plain
                    } else {
                        ActionKind::Primary
                    },
                    Some(plugin_message(PluginEvent::ToggleSandboxCheck)),
                ),
                controls::action(
                    theme,
                    "Copy",
                    ActionKind::Plain,
                    known.then(|| plugin_message(PluginEvent::CopySandboxCheck(report.clone()))),
                ),
            ]
            .spacing(form::TIGHT)
            .into(),
        ];
        if open {
            parts.push(if known {
                text(report)
                    .size(12)
                    .font(iced::Font::MONOSPACE)
                    .color(theme.text)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph)
                    .into()
            } else {
                form::note(
                    theme,
                    "The plugin helper hasn't started in this session, so it hasn't \
                     reported anything. Turn a plugin on, or look at Settings, Plugins \
                     for why the helper isn't running.",
                )
            });
        }
        parts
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

    /// What a plugin's code costs: the processor time and calls of the last
    /// ten seconds and since Yapfast started, and its memory against its cap.
    #[cfg(feature = "plugins")]
    fn usage_section(self, theme: &Theme, plugin: &Installed) -> Element<'a, Message> {
        let usage = &plugin.usage;
        let (cpu_mark, memory_mark) = self.heavy_marks();
        // The value takes the room the label leaves, on one line: the action
        // column a list row gives its button is too narrow for it.
        let line = |label: &'static str, value: String| -> Element<'a, Message> {
            row![
                text(label)
                    .size(14)
                    .color(theme.text)
                    .wrapping(text::Wrapping::None),
                container(
                    text(value)
                        .size(14)
                        .color(theme.secondary)
                        .wrapping(text::Wrapping::None),
                )
                .width(Length::Fill)
                .align_x(Alignment::End),
            ]
            .spacing(16)
            .align_y(Alignment::Center)
            .into()
        };
        let cap = u64::from(plugin.memory_pages) * 65536;
        let memory = match usage.memory {
            Some(bytes) => format!("{} of {}", page::bytes(bytes), page::bytes(cap)),
            None => "Not measured here".to_owned(),
        };
        let mut rows = vec![
            line(
                "Last 10 seconds",
                format!(
                    "{} \u{b7} {} \u{b7} {} calls",
                    processor(usage.recent_cpu),
                    percent(usage.recent_percent()),
                    count(usage.recent_calls)
                ),
            ),
            line(
                "Since Yapfast started",
                format!(
                    "{} \u{b7} {} calls",
                    processor(usage.cpu),
                    count(usage.calls)
                ),
            ),
            line("Memory now", memory),
        ];
        if let Some(peak) = usage.peak_memory {
            rows.push(line("Most at once", page::bytes(peak)));
        }
        let mut body = vec![list_card(theme, rows)];
        if let Some(why) = heavy(usage, cpu_mark, memory_mark) {
            body.push(form::note_in(
                format!("Heavy: {why}. What marks a plugin heavy is in Plugins, Advanced."),
                theme.loud,
            ));
        }
        section(theme, "USAGE", body)
    }

    /// The Discord routes of a plugin's that came close to Discord's rate
    /// limits this session, reached them or went over, the worst first: how
    /// often it asked, how many requests Yapfast held back to stay inside
    /// the limit, and how many Discord refused. None while none did.
    #[cfg(feature = "plugins")]
    fn rates_section(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        use yapfast_core::plugins::rates::Level;
        if plugin.rates.is_empty() {
            return None;
        }
        let rows = plugin
            .rates
            .iter()
            .map(|route| {
                let (said, tone) = match route.level {
                    Level::Refused => ("Refused", theme.danger),
                    Level::Reached => ("Reached the limit", theme.loud),
                    _ => ("Close to the limit", theme.secondary),
                };
                let mut facts = vec![format!(
                    "{} in the last minute, {} this session",
                    yapfast_core::plugins::rates::requests(route.recent),
                    count(route.requests)
                )];
                if let Some(limit) = route.limit {
                    facts.push(format!("Discord allows {limit} at a time"));
                }
                if route.held > 0 {
                    facts.push(format!(
                        "{} held back, {} in all",
                        count(route.held),
                        processor(route.held_for)
                    ));
                }
                if route.refused > 0 {
                    facts.push(format!("{} refused", count(route.refused)));
                }
                if let Some(ago) = route.ago {
                    facts.push(format!("last {} ago", processor(ago)));
                }
                column![
                    row![
                        text(route.route.clone())
                            .size(14)
                            .color(theme.text)
                            .width(Length::Fill)
                            .wrapping(text::Wrapping::WordOrGlyph),
                        text(said).size(12).font(BOLD).color(tone),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                    form::note(theme, facts.join(" \u{b7} ")),
                ]
                .spacing(4)
                .into()
            })
            .collect();
        Some(section(
            theme,
            "DISCORD RATE LIMITS",
            [
                list_card(theme, rows),
                form::note(
                    theme,
                    format!(
                        "{} requests on Discord this session. Nothing is held back beyond what \
                         Discord's limits ask; too many refused requests can get your account \
                         blocked for a while.",
                        count(plugin.discord_requests)
                    ),
                ),
            ],
        ))
    }

    /// Where a plugin runs: what it does in servers joined later, DMs, and
    /// each server this account is in, each with its switch. Off somewhere,
    /// it's off there completely: no events from there, no hooks, nothing it
    /// draws.
    #[cfg(feature = "plugins")]
    fn places_section(self, theme: &Theme, plugin: &Installed) -> Element<'a, Message> {
        use yapfast_core::plugins::scopes::{DMS, Place};
        let look = self.cx.look;
        let scope = &plugin.scope;
        let id = plugin.id.clone();
        let switch_row = |icon: Element<'a, Message>, name: String, place: String| {
            let on = scope.allows(&Place::named(&place));
            let message = plugin_message(PluginEvent::SetPlaceOn {
                id: id.clone(),
                place,
                on: !on,
            });
            row![
                icon,
                text(name)
                    .size(14)
                    .color(theme.text)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::WordOrGlyph),
                form::toggle(theme, on, Some(message)),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .into()
        };
        let chosen = self.s.plugins.dropdown.as_deref() == Some("scope-only");
        let only = scope.only;
        let later_id = id.clone();
        let later = list_row(
            labelled(
                theme,
                "Servers you join later",
                "Whether it runs in a server that isn't listed here yet.",
            ),
            Some(
                form::dropdown(
                    vec!["Runs there".to_owned(), "Stays off".to_owned()],
                    Some(usize::from(only)),
                    chosen,
                    plugin_message(PluginEvent::Dropdown(if chosen {
                        None
                    } else {
                        Some("scope-only".to_owned())
                    })),
                    move |index| {
                        plugin_message(PluginEvent::SetScopeOnly {
                            id: later_id.clone(),
                            only: index == 1,
                        })
                    },
                )
                .width(Length::Fixed(ACTIONS))
                .view(look),
            ),
        );
        let dm_icon: Element<'a, Message> =
            container(look.glyph(crate::pictures::Icon::Plugins, 16, theme.secondary))
                .center(24)
                .into();
        let mut servers: Vec<Element<'a, Message>> = Vec::new();
        for server in self.cx.state.servers.iter().filter(|server| server.discord) {
            let icon: Element<'a, Message> = match server
                .icon
                .as_deref()
                .and_then(|url| self.cx.picture(url, 48, 48, true))
            {
                Some(handle) => iced::widget::image(handle)
                    .width(24)
                    .height(24)
                    .border_radius(12.0)
                    .into(),
                None => {
                    let ground = theme.raised;
                    container(
                        text(crate::rail::server_initials(&server.name))
                            .size(10)
                            .font(BOLD)
                            .color(theme.secondary),
                    )
                    .center(24)
                    .style(move |_| crate::style::rounded(ground, 12))
                    .into()
                }
            };
            servers.push(switch_row(icon, server.name.clone(), server.id.clone()));
        }
        let count = servers.len();
        let mut body = vec![list_card(
            theme,
            vec![
                later,
                switch_row(dm_icon, "Direct messages".to_owned(), DMS.to_owned()),
            ],
        )];
        if count > 0 {
            let list = list_card(theme, servers);
            body.push(if count > 8 {
                scrollable(list).height(Length::Fixed(360.0)).into()
            } else {
                list
            });
        }
        let said = scope
            .summary()
            .unwrap_or_else(|| "Runs everywhere".to_owned());
        body.push(form::note(
            theme,
            format!(
                "{said}. Where it's off it gets no events and holds no sends, and \
                 nothing it draws shows. A server's menu has the same switches under Plugins."
            ),
        ));
        section(theme, "WHERE IT RUNS", body)
    }

    /// A plugin page's head: the way back to the list, small, over the
    /// page's title and a muted line beside it.
    #[cfg(feature = "plugins")]
    fn page_head(self, theme: &Theme, title: String, meta: String) -> Element<'a, Message> {
        let back = controls::action(
            theme,
            "Plugins",
            ActionKind::Ghost,
            Some(plugin_message(PluginEvent::Back)),
        )
        .icon(self.cx.look.icon(
            crate::pictures::Icon::ChevronLeft,
            16,
            crate::theme::rgb(theme.secondary),
        ))
        .small();
        column![
            back,
            row![
                text(title)
                    .size(24)
                    .font(BOLD)
                    .color(theme.text)
                    .wrapping(text::Wrapping::WordOrGlyph),
                text(meta).size(13).color(theme.muted),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .wrap(),
        ]
        .spacing(8)
        .into()
    }

    /// The sounds a plugin replaces, each with the person's own file in
    /// place of the plugin's if they picked one: a file per event, and the
    /// way back to the plugin's.
    #[cfg(feature = "plugins")]
    fn sounds(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        let id = yapfast_plugin_api::PluginId::parse(&plugin.id).ok()?;
        let sounds = self
            .cx
            .app
            .state
            .plugins
            .as_ref()
            .map(|plugins| plugins.replaced_sounds(&id))
            .unwrap_or_default();
        if sounds.is_empty() {
            return None;
        }
        let mut rows: Vec<Element<'a, Message>> = sounds
            .into_iter()
            .map(|(event, picked)| {
                let pick = controls::action(
                    theme,
                    if picked {
                        "Change file…"
                    } else {
                        "Choose file…"
                    },
                    ActionKind::Plain,
                    Some(plugin_message(PluginEvent::PickSound {
                        id: plugin.id.clone(),
                        event: event.clone(),
                    })),
                )
                .small();
                let mut buttons = row![pick].spacing(8);
                if picked {
                    buttons = buttons.push(
                        controls::action(
                            theme,
                            "Use the plugin's",
                            ActionKind::Plain,
                            Some(plugin_message(PluginEvent::SetSound {
                                id: plugin.id.clone(),
                                event: event.clone(),
                                file: None,
                            })),
                        )
                        .small(),
                    );
                }
                list_row(
                    column![
                        text(sound_label(&event)).size(14).color(theme.text),
                        form::note(
                            theme,
                            if picked {
                                "Your own file"
                            } else {
                                "The plugin's sound"
                            },
                        ),
                    ]
                    .spacing(4),
                    Some(buttons.into()),
                )
            })
            .collect();
        if let Some(problem) = &self.s.plugins.sound_problem {
            rows.push(text(problem.clone()).size(12).color(theme.danger).into());
        }
        Some(section(theme, "SOUNDS", [list_card(theme, rows)]))
    }

    /// Removing the plugin, at the foot of its page as the other pages keep
    /// what can't be undone: a line saying what it does and an outlined
    /// Uninstall, which asks once more with the choice of its data.
    #[cfg(feature = "plugins")]
    fn remove_section(self, theme: &Theme, plugin: &Installed) -> Element<'a, Message> {
        let id = plugin.id.clone();
        let body: Element<'a, Message> = if self.s.plugins.uninstalling.as_deref()
            == Some(id.as_str())
        {
            form::group([
                form::note(
                    theme,
                    format!(
                        "Uninstall {}? Its settings and what it stored can stay, for if \
                             you install it again.",
                        plugin.name
                    ),
                ),
                form::buttons([
                    controls::action(
                        theme,
                        "Uninstall",
                        ActionKind::Danger,
                        Some(plugin_message(PluginEvent::Uninstall {
                            id: id.clone(),
                            delete_data: false,
                        })),
                    )
                    .small()
                    .into(),
                    controls::action(
                        theme,
                        "Uninstall and delete its data",
                        ActionKind::Danger,
                        Some(plugin_message(PluginEvent::Uninstall {
                            id,
                            delete_data: true,
                        })),
                    )
                    .small()
                    .into(),
                    controls::action(
                        theme,
                        "Cancel",
                        ActionKind::Ghost,
                        Some(plugin_message(PluginEvent::AskUninstall(None))),
                    )
                    .small()
                    .into(),
                ]),
            ])
        } else {
            list_row(
                labelled(
                    theme,
                    "Uninstall",
                    "Removes the plugin and what it adds. You choose whether its settings and data go too.",
                ),
                Some(
                    controls::action(
                        theme,
                        "Uninstall",
                        ActionKind::Plain,
                        Some(plugin_message(PluginEvent::AskUninstall(Some(id)))),
                    )
                    .small()
                    .into(),
                ),
            )
        };
        section(theme, "REMOVE", [list_card(theme, vec![body])])
    }

    /// What the plugin changes in Yapfast's own interface, each change said
    /// in words, those refused with why, and the switch that turns them off
    /// while it keeps running.
    #[cfg(feature = "plugins")]
    fn looks(self, theme: &Theme, plugin: &Installed) -> Vec<Element<'a, Message>> {
        let Some(manifest) = self
            .cx
            .app
            .plugin_interfaces()
            .into_iter()
            .find(|manifest| manifest.id == plugin.id)
        else {
            return Vec::new();
        };
        let checked = yapfast_core::plugins::ui::check(&manifest);
        if checked.changes.is_empty() && checked.refused.is_empty() {
            return Vec::new();
        }
        let on = !self.cx.layout.plugin_looks_off.contains(&plugin.id);
        let switch = form::switch(
            "Apply its changes to Yapfast's look",
            on,
            Some(plugin_message(PluginEvent::SetLooks {
                id: plugin.id.clone(),
                on: !on,
            })),
        )
        .description(
            "Colours, sizes, menu rows and parts. Sign-in, security questions, \
                 dialogs that ask for your consent and this page always show \
                 Yapfast's own look.",
        )
        .view(self.cx.look);
        let mut lines: Vec<Element<'a, Message>> = Vec::new();
        for change in &checked.changes {
            lines.push(list_row(
                text(change.words())
                    .size(14)
                    .color(if on { theme.text } else { theme.muted })
                    .width(Length::Fill),
                None,
            ));
        }
        for refused in &checked.refused {
            lines.push(list_row(
                column![
                    text(refused.what.clone()).size(14).color(theme.muted),
                    form::note(theme, format!("Not applied, as {}.", refused.why)),
                ]
                .spacing(2),
                None,
            ));
        }
        let mut body = vec![switch];
        if !lines.is_empty() {
            body.push(list_card(theme, lines));
        }
        vec![section(theme, "CHANGES TO YAPFAST'S LOOK", body)]
    }

    /// The devtools on a plugin's page, while they are on: its console, the
    /// slots it draws in, the calls it made with their timing and size, its
    /// processor time and memory, and Reload.
    #[cfg(feature = "plugins")]
    fn devtools(self, theme: &'a Theme, plugin: &Installed) -> Vec<Element<'a, Message>> {
        let kept = yapfast_core::plugins::devtools::snapshot(&plugin.id).unwrap_or_default();
        let cpu = kept.cpu.map_or_else(
            || "no processor time reported yet".to_owned(),
            |cpu| format!("{:.1} ms of processor time", cpu.as_secs_f64() * 1000.0),
        );
        let memory = yapfast_core::plugins::page::memory(plugin.memory_pages).0;
        // The memory figure is the instance's ceiling, said as one: Extism
        // keeps an instance's store to itself, so what it uses right now
        // can't be read (docs/plugins/host.md).
        let memory = memory.strip_prefix("Uses up to ").unwrap_or(&memory);
        let usage = format!(
            "{cpu} \u{b7} {} host calls \u{b7} a ceiling of {memory} (what it uses now isn't reported)",
            kept.calls,
        );
        let mut parts = vec![
            row![
                text(usage)
                    .size(13)
                    .color(theme.secondary)
                    .width(Length::Fill),
                controls::action(
                    theme,
                    "Reload",
                    ActionKind::Plain,
                    Some(plugin_message(PluginEvent::Restart(plugin.id.clone()))),
                )
                .small(),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into(),
        ];
        let mut tabs = row![].spacing(4);
        for (tab, label) in [
            (DevTab::Console, "Console"),
            (DevTab::Slots, "Slots"),
            (DevTab::Calls, "Calls"),
        ] {
            let chosen = self.s.plugins.dev_tab == tab;
            let ink = if chosen { theme.text } else { theme.muted };
            tabs = tabs.push(
                button(
                    container(text(label).size(13).font(BOLD).color(ink))
                        .padding([5, 10])
                        .style(move |_| {
                            if chosen {
                                crate::style::rounded(theme.raised, 6)
                            } else {
                                container::Style::default()
                            }
                        }),
                )
                .padding(0)
                .on_press(plugin_message(PluginEvent::DevTab(tab)))
                .style(controls::ink_style(Color::TRANSPARENT, Color::TRANSPARENT)),
            );
        }
        parts.push(tabs.into());
        let mono = |words: String, ink: Color| -> Element<'a, Message> {
            text(words)
                .size(12)
                .font(iced::Font::MONOSPACE)
                .color(ink)
                .width(Length::Fill)
                .wrapping(text::Wrapping::WordOrGlyph)
                .into()
        };
        let lines: Vec<Element<'a, Message>> = match self.s.plugins.dev_tab {
            DevTab::Console => {
                if plugin.log.is_empty() {
                    vec![form::note(theme, "It hasn't logged anything.")]
                } else {
                    plugin
                        .log
                        .iter()
                        .map(|line| {
                            mono(
                                format!("{} {}", line.at, line.text),
                                if line.error { theme.danger } else { theme.text },
                            )
                        })
                        .collect()
                }
            }
            DevTab::Slots => {
                let mut lines = Vec::new();
                if let Some(slots) = self.cx.state.plugin_slots.as_deref() {
                    for drawn in slots.all_drawn() {
                        let Some(name) = slots.names().get(drawn.plugin) else {
                            continue;
                        };
                        if name.id != plugin.id {
                            continue;
                        }
                        let shown = slots
                            .drawn(drawn.slot)
                            .any(|shown| shown.plugin == drawn.plugin);
                        let cells = drawn.tree.cells();
                        let kinds: Vec<String> = cells
                            .iter()
                            .take(12)
                            .map(|cell| format!("{:?}", cell.kind).to_lowercase())
                            .collect();
                        lines.push(mono(
                            format!(
                                "{}  {} cells{}{}  {}",
                                drawn.slot.id(),
                                cells.len(),
                                drawn
                                    .tree
                                    .part
                                    .as_deref()
                                    .map(|part| format!(", part {part}"))
                                    .unwrap_or_default(),
                                if shown {
                                    ""
                                } else {
                                    ", waiting: the slot is full"
                                },
                                kinds.join(" "),
                            ),
                            theme.text,
                        ));
                    }
                }
                if lines.is_empty() {
                    lines.push(form::note(theme, "It draws in no slot now."));
                }
                lines
            }
            DevTab::Calls => {
                if kept.records.is_empty() {
                    vec![form::note(
                        theme,
                        "No calls since the devtools were turned on.",
                    )]
                } else {
                    kept.records
                        .iter()
                        .rev()
                        .map(|record| {
                            let at =
                                yapfast_core::clock::time_with(record.at_ms / 1000, false, true);
                            let took = record.took.map_or_else(
                                || "…".to_owned(),
                                |took| format!("{:.2} ms", took.as_secs_f64() * 1000.0),
                            );
                            let words = match record.way {
                                yapfast_core::plugins::devtools::Way::Call => format!(
                                    "{at}  \u{2192} {}  {} B sent, {} B back, {took}, {}",
                                    record.what,
                                    record.sent,
                                    record.answered.unwrap_or(0),
                                    record.outcome
                                ),
                                yapfast_core::plugins::devtools::Way::Handed => {
                                    format!("{at}  \u{2190} {}  {} B", record.what, record.sent)
                                }
                            };
                            let ink = match record.outcome {
                                "denied" | "error" => theme.danger,
                                "" => theme.muted,
                                _ => theme.text,
                            };
                            mono(words, ink)
                        })
                        .collect()
                }
            }
        };
        // A short console is as tall as what it holds; a long one scrolls,
        // kept at its newest line.
        let height = if lines.len() > 8 {
            Length::Fixed(240.0)
        } else {
            Length::Shrink
        };
        parts.push(form::card(
            theme,
            scrollable(container(form::group(lines)).padding([0, 8]))
                .anchor_bottom()
                .height(height),
        ));
        vec![section(theme, "DEVTOOLS", parts)]
    }

    /// A plugin's own settings page: what it draws on it, its cells named by
    /// its settings' keys showing and saving their values, or its settings'
    /// form while it hasn't drawn one; and Reset to defaults.
    #[cfg(feature = "plugins")]
    fn custom_page(self, id: &str) -> Element<'a, Message> {
        let theme = self.cx.look.theme;
        let view = self.s.plugins.view(self.cx.app);
        let Some(plugin) = view.plugin(id) else {
            return form::page([form::note(theme, "That plugin isn't installed.")]);
        };
        // Whose page it is, so nothing on it passes for Yapfast's own.
        let mut parts: Vec<Element<'a, Message>> = vec![self.page_head(
            theme,
            format!("{} settings", plugin.name),
            format!("Drawn by the plugin {}", plugin.id),
        )];
        if let Some(refusal) = refused_settings(theme, plugin) {
            parts.push(refusal);
        }
        let drawn =
            self.cx.state.plugin_slots.as_deref().and_then(|slots| {
                slots.drawn_by(id, yapfast_core::plugins::slots::Slot::SettingsPage)
            });
        match drawn {
            Some(drawn) => {
                let paint = plugin_tree::Paint {
                    look: self.cx.look,
                    local: &self.s.plugins.local,
                    images: &self.cx.plugin_kept.images,
                    plugin: self.s.plugins.open.as_deref().unwrap_or_default(),
                    slot: yapfast_core::plugins::slots::Slot::SettingsPage,
                    owner: "",
                };
                // A `settings_form` row is the manifest's form, drawn where it
                // is, between cards of what the plugin drew around it.
                let rows = &drawn.tree.rows;
                let mut start = 0;
                for (at, row) in rows.iter().enumerate() {
                    let Some(embedded) = row
                        .cells
                        .iter()
                        .find(|cell| cell.kind == yapfast_core::plugins::ui::Kind::SettingsForm)
                    else {
                        continue;
                    };
                    // A caption right over the form heads the form's card,
                    // never ends the card before it on its own.
                    let captioned = at > start
                        && rows[at - 1].cells.len() == 1
                        && rows[at - 1].cells[0].kind == yapfast_core::plugins::ui::Kind::Caption;
                    let end = if captioned { at - 1 } else { at };
                    if start < end {
                        parts.push(form::card(
                            theme,
                            plugin_tree::draw_rows(paint, &rows[start..end], |act| {
                                plugin_message(PluginEvent::Act { key: None, act })
                            }),
                        ));
                    }
                    let mut shown = self.setting_rows(theme, &embedded.options);
                    // A caption over a form that draws nothing heads nothing.
                    if captioned && !shown.is_empty() {
                        shown.insert(
                            0,
                            plugin_tree::draw_rows(paint, &rows[end..at], |act| {
                                plugin_message(PluginEvent::Act { key: None, act })
                            }),
                        );
                    }
                    if !shown.is_empty() {
                        parts.push(form::card(theme, form::page(shown)));
                    }
                    start = at + 1;
                }
                if start == 0 || start < rows.len() {
                    parts.push(form::card(
                        theme,
                        plugin_tree::draw_rows(paint, &rows[start..], |act| {
                            plugin_message(PluginEvent::Act { key: None, act })
                        }),
                    ));
                }
                if let Some(form_state) = self.s.plugins.form.as_ref() {
                    for refused in form_state.refused.values() {
                        parts.push(form::error(theme, refused.message.clone()).into());
                    }
                }
            }
            None => {
                parts.push(form::note(
                    theme,
                    if plugin.enabled {
                        "The plugin draws its page while it runs. Until it does, \
                         these are its settings."
                    } else {
                        "Turn the plugin on for its own page. These are its settings."
                    },
                ));
                parts.extend(self.settings_form(theme));
                return form::page(parts);
            }
        }
        parts.push(self.reset_line(theme));
        form::page(parts)
    }

    /// Reset to defaults, which asks first: a list's rows go with it.
    #[cfg(feature = "plugins")]
    fn reset_line(self, theme: &Theme) -> Element<'a, Message> {
        if self.s.plugins.resetting {
            return form::group([
                form::note(
                    theme,
                    "Put every setting of this plugin back to its default? Lists lose their rows.",
                ),
                form::buttons([
                    controls::action(
                        theme,
                        "Reset",
                        ActionKind::Danger,
                        Some(plugin_message(PluginEvent::ResetSettings)),
                    )
                    .into(),
                    controls::action(
                        theme,
                        "Cancel",
                        ActionKind::Ghost,
                        Some(plugin_message(PluginEvent::AskReset(false))),
                    )
                    .into(),
                ]),
            ]);
        }
        controls::action(
            theme,
            "Reset to defaults",
            ActionKind::Ghost,
            Some(plugin_message(PluginEvent::AskReset(true))),
        )
        .small()
        .into()
    }

    #[cfg(feature = "plugins")]
    fn plugin_actions(self, theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
        let id = plugin.id.clone();
        let mut buttons: Vec<Element<'a, Message>> = Vec::new();
        if suspended(plugin) {
            buttons.push(
                controls::action(
                    theme,
                    "Restart",
                    ActionKind::Primary,
                    Some(plugin_message(PluginEvent::Restart(id.clone()))),
                )
                .into(),
            );
        }
        if let Some(update) = &plugin.update {
            buttons.push(
                controls::action(
                    theme,
                    format!("Update to {}", update_target(&plugin.version, update)),
                    ActionKind::Primary,
                    Some(plugin_message(PluginEvent::Update(id.clone()))),
                )
                .into(),
            );
        }
        if plugin.previous.is_some() {
            buttons.push(
                controls::action(
                    theme,
                    "Roll back",
                    ActionKind::Plain,
                    Some(plugin_message(PluginEvent::RollBack(id))),
                )
                .into(),
            );
        }
        (!buttons.is_empty()).then(|| form::buttons(buttons))
    }

    /// The open plugin's form: a row per setting it declares, the ones its
    /// own `show` rules hide left out.
    #[cfg(feature = "plugins")]
    fn settings_form(self, theme: &'a Theme) -> Vec<Element<'a, Message>> {
        let rows = self.setting_rows(theme, &[]);
        if rows.is_empty() {
            return Vec::new();
        }
        let reset = self.reset_line(theme);
        vec![section(
            theme,
            "SETTINGS",
            [form::card(theme, form::page([form::page(rows), reset]))],
        )]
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
        let mut rows = column![text(setting.label.clone()).size(15).color(if enabled {
            theme.text
        } else {
            theme.muted
        })]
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
                            plugin_message(PluginEvent::Draft {
                                at: at.clone(),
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
                        (enabled && typed)
                            .then(|| plugin_message(PluginEvent::Submit(key.clone()))),
                    )
                    .small(),
                ]
                .spacing(6)
                .into()
            }
            SettingKind::String(spec) => {
                let text_value = self.draft_or(&key, value);
                plugin_tree::boxed_field(
                    theme,
                    format!("plugin-setting-{key}"),
                    &spec.placeholder,
                    &text_value,
                )
                .secure(spec.secret)
                .on_input({
                    let at = key.clone();
                    move |text| {
                        plugin_message(PluginEvent::Draft {
                            at: at.clone(),
                            text,
                        })
                    }
                })
                .on_submit(plugin_message(PluginEvent::Submit(key.clone())))
                .into()
            }
            SettingKind::Slider(range) | SettingKind::Number(range) => {
                let number = match value {
                    Some(Value::Number(number)) => *number,
                    _ => range.default,
                };
                let (min, max) = (range.min.unwrap_or(0.0), range.max.unwrap_or(100.0));
                let step = range.step;
                if matches!(setting.kind, SettingKind::Slider(_)) {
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
                } else {
                    let at = key.clone();
                    let shown = self.draft_or(&key, value);
                    plugin_tree::boxed_field(theme, format!("plugin-setting-{key}"), "", &shown)
                        .on_input({
                            let at = at.clone();
                            move |text| {
                                plugin_message(PluginEvent::Draft {
                                    at: at.clone(),
                                    text,
                                })
                            }
                        })
                        .on_submit(plugin_message(PluginEvent::Submit(at)))
                        .into()
                }
            }
            SettingKind::Integer { .. } => {
                let at = key.clone();
                let shown = self.draft_or(&key, value);
                plugin_tree::boxed_field(theme, format!("plugin-setting-{key}"), "", &shown)
                    .on_input({
                        let at = at.clone();
                        move |text| {
                            plugin_message(PluginEvent::Draft {
                                at: at.clone(),
                                text,
                            })
                        }
                    })
                    .on_submit(plugin_message(PluginEvent::Submit(at)))
                    .into()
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
                    let mut line = row![].spacing(8).align_y(Alignment::Center);
                    for field in fields {
                        let cell = record.get(&field.key);
                        line = line.push(self.list_field(theme, &key, index, field, cell, enabled));
                    }
                    line = line.push(Space::new().width(Length::Fill));
                    let remove: Element<'a, Message> = controls::action(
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
                    .small()
                    .into();
                    line = line.push(remove);
                    if index > 0 {
                        let up: Element<'a, Message> = controls::action(
                            theme,
                            "Up",
                            ActionKind::Ghost,
                            enabled.then(|| {
                                plugin_message(PluginEvent::MoveRow {
                                    key: key.clone(),
                                    row: index,
                                    to: index as i32 - 1,
                                })
                            }),
                        )
                        .small()
                        .into();
                        line = line.push(up);
                    }
                    if index + 1 < records.len() {
                        let down: Element<'a, Message> = controls::action(
                            theme,
                            "Down",
                            ActionKind::Ghost,
                            enabled.then(|| {
                                plugin_message(PluginEvent::MoveRow {
                                    key: key.clone(),
                                    row: index,
                                    to: index as i32 + 1,
                                })
                            }),
                        )
                        .small()
                        .into();
                        line = line.push(down);
                    }
                    lines.push(line.into());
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
                rows = rows.push(column(lines).spacing(6));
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
        let at = address(key, Some((row, &field.key)));
        let look = self.cx.look;
        let label = field.label.clone();
        let control: Element<'a, Message> = match &field.kind {
            SettingKind::Bool { .. } => {
                let on = matches!(value, Some(Value::Bool(true)));
                let key = key.to_owned();
                let field_key = field.key.clone();
                form::switch(
                    label,
                    on,
                    enabled.then(|| {
                        plugin_message(PluginEvent::SetField {
                            key,
                            row,
                            field: field_key,
                            value: if on { "false" } else { "true" }.to_owned(),
                        })
                    }),
                )
                .view(look)
            }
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
                .width(Length::Fixed(160.0))
                .enabled(enabled)
                .view(look)
            }
            _ => {
                let shown = self.draft_or(&at, value);
                let submitted = at.clone();
                plugin_tree::boxed_field(theme, format!("plugin-list-{at}"), &field.label, &shown)
                    .on_input(move |text| {
                        plugin_message(PluginEvent::Draft {
                            at: at.clone(),
                            text,
                        })
                    })
                    .on_submit(plugin_message(PluginEvent::Submit(submitted)))
                    .width(Length::Fixed(160.0))
                    .into()
            }
        };
        container(control).into()
    }

    /// What a field shows: the person's unsent text, else the setting's
    /// value written out, a number as the person would type it.
    #[cfg(feature = "plugins")]
    fn draft_or(&self, at: &str, value: Option<&'a Value>) -> std::borrow::Cow<'a, str> {
        use std::borrow::Cow;
        if let Some(text) = self.s.plugins.drafts.get(at) {
            return Cow::Borrowed(text.as_str());
        }
        match value {
            Some(Value::Text(text)) => Cow::Borrowed(text.as_str()),
            Some(Value::Number(number)) => Cow::Owned(trim(*number)),
            Some(Value::Integer(number)) => Cow::Owned(number.to_string()),
            Some(Value::Bool(on)) => Cow::Borrowed(if *on { "true" } else { "false" }),
            _ => Cow::Borrowed(""),
        }
    }
}

/// What the helper process is doing.
#[cfg(feature = "plugins")]
fn helper_line<'a>(theme: &Theme, helper: &Helper) -> Option<Element<'a, Message>> {
    let words = match helper {
        Helper::Running { memory } => match memory {
            Some(used) => format!(
                "The plugin helper is running, using {}.",
                page::bytes(*used)
            ),
            None => "The plugin helper is running.".to_owned(),
        },
        Helper::Stopped => return None,
        Helper::Missing => {
            "The yapfast-plugins helper isn't beside Yapfast, so no plugin can run here.".to_owned()
        }
        Helper::Crashed => {
            "The helper crashed three times in a minute, so plugins stay off until Yapfast restarts."
                .to_owned()
        }
    };
    Some(form::note(theme, words))
}

/// One installed plugin: the switch that runs it, under its name and what it
/// does; what it's doing; and its Details, its own Settings page when it has
/// one, and Restart after it was suspended.
#[cfg(feature = "plugins")]
fn installed_row<'a>(
    look: crate::look::Look<'a>,
    plugin: &Installed,
    page: bool,
    heavy: Option<String>,
) -> Element<'a, Message> {
    let theme = look.theme;
    let switch = form::switch(
        plugin.name.clone(),
        plugin.enabled,
        Some(plugin_message(PluginEvent::SetEnabled {
            id: plugin.id.clone(),
            enabled: !plugin.enabled,
        })),
    )
    .description(plugin.description.clone())
    .view(look);
    let status = plugin.status.text();
    let mut facts = column![
        text(format!("Version {}", plugin.version))
            .size(12)
            .color(theme.muted)
    ]
    .spacing(2);
    // A plugin with a powerful permission is marked wherever it is listed, in
    // the danger tone, for as long as it is installed.
    if powerful_of(&plugin.capabilities)
        .iter()
        .any(|capability| capability.is_powerful())
    {
        facts = facts.push(text("POWERFUL").size(11).font(BOLD).color(theme.danger));
    }
    // What it costs now, while it runs or ran this session: the heavy ones
    // in the warning tone, with why.
    let usage = &plugin.usage;
    if usage.calls > 0 || usage.memory.is_some_and(|bytes| bytes > 0) {
        let now = match usage.memory {
            Some(bytes) => format!(
                "{} processor \u{b7} {}",
                percent(usage.recent_percent()),
                page::bytes(bytes)
            ),
            None => format!("{} processor", percent(usage.recent_percent())),
        };
        match &heavy {
            Some(why) => {
                facts = facts.push(
                    row![
                        text("HEAVY").size(11).font(BOLD).color(theme.loud),
                        text(now).size(12).color(theme.loud),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                );
                facts = facts.push(text(why.clone()).size(12).color(theme.muted));
            }
            None => facts = facts.push(text(now).size(12).color(theme.muted)),
        }
    }
    if !status.is_empty() {
        facts = facts.push(
            text(status)
                .size(12)
                .color(tone_colour(theme, plugin.status.tone())),
        );
    }
    // Where it runs, when it isn't everywhere.
    if let Some(places) = plugin.scope.summary() {
        facts = facts.push(text(places).size(12).color(theme.muted));
    }
    if let Some(update) = &plugin.update {
        facts = facts.push(
            row![
                text("UPDATE").size(11).font(BOLD).color(theme.accent),
                text(update_words(&plugin.version, update))
                    .size(12)
                    .color(theme.accent),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        );
        if !update.changes.is_empty() {
            facts = facts.push(text(update.changes.clone()).size(12).color(theme.muted));
        }
        if !update.adds.is_empty() {
            facts = facts.push(
                text("It asks for more than it had, so you review it first.")
                    .size(12)
                    .color(theme.loud),
            );
        }
    }
    let mut buttons: Vec<Element<'a, Message>> = Vec::new();
    if plugin.update.is_some() {
        buttons.push(
            controls::action(
                theme,
                "Update",
                ActionKind::Primary,
                Some(plugin_message(PluginEvent::Update(plugin.id.clone()))),
            )
            .small()
            .into(),
        );
    }
    if suspended(plugin) {
        buttons.push(
            controls::action(
                theme,
                "Restart",
                ActionKind::Primary,
                Some(plugin_message(PluginEvent::Restart(plugin.id.clone()))),
            )
            .small()
            .into(),
        );
    }
    if page {
        buttons.push(
            controls::action(
                theme,
                "Settings",
                ActionKind::Plain,
                Some(plugin_message(PluginEvent::OpenSettings(plugin.id.clone()))),
            )
            .small()
            .into(),
        );
    }
    buttons.push(
        controls::action(
            theme,
            "Details",
            ActionKind::Plain,
            Some(plugin_message(PluginEvent::Open(plugin.id.clone()))),
        )
        .small()
        .into(),
    );
    column![
        switch,
        row![
            container(facts).width(Length::Fill),
            row(buttons).spacing(8).align_y(Alignment::Center),
        ]
        .spacing(16)
        .align_y(Alignment::Center),
    ]
    .spacing(8)
    .into()
}

/// The line a plugin page shows where its settings would be when the host
/// refused them: why, in the checker's words, which the log has too.
#[cfg(feature = "plugins")]
fn refused_settings<'a>(theme: &Theme, plugin: &Installed) -> Option<Element<'a, Message>> {
    let why = plugin.settings_refused.as_ref()?;
    Some(section(
        theme,
        "SETTINGS",
        [list_card(
            theme,
            vec![
                column![
                    text("Its settings couldn't be used")
                        .size(14)
                        .font(BOLD)
                        .color(theme.danger),
                    form::note(
                        theme,
                        format!("Yapfast refused the plugin's manifest: {why}. The plugin's author can fix it."),
                    ),
                ]
                .spacing(4)
                .into(),
            ],
        )],
    ))
}

/// Whether a plugin is stopped for this session after its failures, which
/// Restart undoes.
#[cfg(feature = "plugins")]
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

/// "1.0.0 to 1.1.0": the two versions an update goes between, or "New build"
/// when the version is the same and the module isn't.
#[cfg(feature = "plugins")]
fn update_words(version: &str, update: &page::Update) -> String {
    if version.is_empty() {
        format!("Version {}", update.version)
    } else if version == update.version {
        "New build".to_owned()
    } else {
        format!("{version} to {}", update.version)
    }
}

/// How many plugins have an update, and how many of those Update all does:
/// the rest ask for more than they had and are updated from their rows.
#[cfg(feature = "plugins")]
fn updates_counted(installed: &[Installed]) -> (usize, usize) {
    let all = installed
        .iter()
        .filter(|plugin| plugin.update.is_some())
        .count();
    let easy = installed
        .iter()
        .filter(|plugin| {
            plugin
                .update
                .as_ref()
                .is_some_and(|update| update.adds.is_empty())
        })
        .count();
    (all, easy)
}

/// The Installed tab's line over its list when plugins have updates: how many,
/// and Update all for those that ask for nothing new.
#[cfg(feature = "plugins")]
fn updates_banner<'a>(theme: &Theme, installed: &[Installed]) -> Option<Element<'a, Message>> {
    let (all, easy) = updates_counted(installed);
    if all == 0 {
        return None;
    }
    let mut says = format!("{all} update{} available", if all == 1 { "" } else { "s" });
    if easy < all {
        says = format!("{says} \u{b7} {} to review", all - easy);
    }
    let mut line = row![container(text(says).size(14).color(theme.text)).width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    if easy > 0 {
        line = line.push(
            controls::action(
                theme,
                format!("Update all ({easy})"),
                ActionKind::Primary,
                Some(plugin_message(PluginEvent::UpdateAll)),
            )
            .small(),
        );
    }
    Some(list_card(theme, vec![line.into()]))
}

#[cfg(feature = "plugins")]
fn suspended(plugin: &Installed) -> bool {
    matches!(plugin.status, page::Status::Suspended(_))
}

/// The installed plugins in the two groups the tab lists, those turned on and
/// those turned off, each in `sort`'s order. The view lists them by id; a sort
/// by what they cost puts the most first, and ties keep that order.
#[cfg(feature = "plugins")]
fn grouped(matching: Vec<&Installed>, sort: Sort) -> (Vec<&Installed>, Vec<&Installed>) {
    let (mut on, mut off): (Vec<&Installed>, Vec<&Installed>) =
        matching.into_iter().partition(|plugin| plugin.enabled);
    for group in [&mut on, &mut off] {
        match sort {
            Sort::Name => group.sort_by_cached_key(|plugin| plugin.name.to_lowercase()),
            Sort::CpuNow => {
                group.sort_by_key(|plugin| std::cmp::Reverse(plugin.usage.recent_cpu));
            }
            Sort::Memory => group.sort_by_key(|plugin| std::cmp::Reverse(plugin.usage.memory)),
            Sort::CpuTotal => group.sort_by_key(|plugin| std::cmp::Reverse(plugin.usage.cpu)),
        }
    }
    (on, off)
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

/// A tag the marketplace's dropdown lists: its lowercase name, the name it
/// shows (one case whichever way plugins wrote it), and how many plugins carry
/// it.
#[cfg(feature = "plugins")]
#[derive(Clone, Debug, PartialEq, Eq)]
struct TagCount {
    key: String,
    label: String,
    count: usize,
}

/// A tag's name as the dropdown shows it. Plugins write "fun", "Fun" and "FUN"
/// for one tag, so they are shown one way: a short name in capitals stays in
/// them (`DM`, `AI`), a name written with capitals inside it keeps them
/// (`BetterDiscord`), and any other has its first letter in capitals and the
/// rest in lower case.
#[cfg(feature = "plugins")]
fn tag_label<'n>(spellings: impl IntoIterator<Item = &'n str>) -> String {
    let spellings: Vec<&str> = spellings.into_iter().collect();
    let letters = |name: &str| name.chars().filter(|each| each.is_alphabetic()).count();
    if let Some(mixed) = spellings.iter().find(|name| {
        name.chars().skip(1).any(char::is_uppercase) && name.chars().any(char::is_lowercase)
    }) {
        return (*mixed).to_owned();
    }
    if let Some(short) = spellings
        .iter()
        .find(|name| (2..=4).contains(&letters(name)) && !name.chars().any(char::is_lowercase))
    {
        return (*short).to_owned();
    }
    let lower = spellings
        .first()
        .map(|name| name.to_lowercase())
        .unwrap_or_default();
    let mut chars = lower.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The tags a plugin has, lowercase and once each: its tags and its category.
#[cfg(feature = "plugins")]
fn tags_of_listing(listing: &Listing) -> Vec<(String, &str)> {
    let mut found: Vec<(String, &str)> = Vec::new();
    for name in
        std::iter::once(listing.category.as_str()).chain(listing.tags.iter().map(String::as_str))
    {
        let name = name.trim();
        let key = name.to_lowercase();
        if !key.is_empty() && !found.iter().any(|(seen, _)| *seen == key) {
            found.push((key, name));
        }
    }
    found
}

/// Every tag the plugin listings carry, most carried first and then by name:
/// the tags and the categories are one list, and "fun" and "Fun" are one tag.
#[cfg(feature = "plugins")]
fn tags_of(listings: &[Listing]) -> Vec<TagCount> {
    let mut counts: Vec<(TagCount, Vec<&str>)> = Vec::new();
    for listing in listings
        .iter()
        .filter(|listing| listing.kind == page::Kind::Plugin)
    {
        for (key, label) in tags_of_listing(listing) {
            match counts.iter_mut().find(|(tag, _)| tag.key == key) {
                Some((tag, spellings)) => {
                    tag.count += 1;
                    if !spellings.contains(&label) {
                        spellings.push(label);
                    }
                }
                None => counts.push((
                    TagCount {
                        key,
                        label: String::new(),
                        count: 1,
                    },
                    vec![label],
                )),
            }
        }
    }
    let mut counts: Vec<TagCount> = counts
        .into_iter()
        .map(|(mut tag, spellings)| {
            tag.label = tag_label(spellings);
            tag
        })
        .collect();
    counts.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.key.cmp(&b.key)));
    counts
}

/// The dropdown's order: the tags switched on first, then the rest, each in
/// the order [`tags_of`] gives.
#[cfg(feature = "plugins")]
fn tags_in_order<'t>(tags: &'t [TagCount], on: &BTreeSet<String>) -> Vec<&'t TagCount> {
    let (lit, rest): (Vec<&TagCount>, Vec<&TagCount>) =
        tags.iter().partition(|tag| on.contains(&tag.key));
    lit.into_iter().chain(rest).collect()
}

/// How far the marketplace's rows and cards are apart, and the least a card
/// is wide: as many fit across as the page has room for, up to three.
#[cfg(feature = "plugins")]
const CARD_GAP: f32 = 12.0;
#[cfg(feature = "plugins")]
const CARD_MIN: f32 = 240.0;
#[cfg(feature = "plugins")]
const CARD_MOST: usize = 3;
/// A row's icon and a card's, in the view's units.
#[cfg(feature = "plugins")]
const ICON: u32 = 36;
/// The room above and below a marketplace row, so about nine fit on a page.
#[cfg(feature = "plugins")]
const ROW_PAD: u16 = 8;

/// How many cards go across `width`.
#[cfg(feature = "plugins")]
fn card_columns(width: f32) -> usize {
    (((width + CARD_GAP) / (CARD_MIN + CARD_GAP)).floor() as usize).clamp(1, CARD_MOST)
}

/// The width a card's description has in a grid `width` wide: the card's,
/// inside its edge and padding.
#[cfg(feature = "plugins")]
fn card_words(width: f32) -> f32 {
    let across = card_columns(width) as f32;
    let card = (width - CARD_GAP * (across - 1.0)) / across;
    (card - 2.0 - 24.0).max(0.0)
}

/// The plugin listings the marketplace shows for the tags switched on and a
/// search, in `sort`'s order: one that has any tag on, or every one when none
/// is on (or none that is on is in this catalog, as one read again can leave).
#[cfg(feature = "plugins")]
fn matching_listings<'l>(
    listings: &'l [Listing],
    on: &BTreeSet<String>,
    query: &str,
    sort: MarketSort,
) -> Vec<&'l Listing> {
    let known = tags_of(listings);
    let wanted: BTreeSet<&str> = known
        .iter()
        .map(|tag| tag.key.as_str())
        .filter(|key| on.contains(*key))
        .collect();
    let mut found: Vec<&Listing> = listings
        .iter()
        .filter(|listing| listing.kind == page::Kind::Plugin)
        .filter(|listing| {
            wanted.is_empty()
                || tags_of_listing(listing)
                    .iter()
                    .any(|(key, _)| wanted.contains(key.as_str()))
        })
        .filter(|listing| listing.matches(query))
        .collect();
    match sort {
        MarketSort::Name => found.sort_by_cached_key(|listing| listing.name.to_lowercase()),
        MarketSort::Author => found.sort_by_cached_key(|listing| {
            (listing.author.to_lowercase(), listing.name.to_lowercase())
        }),
        MarketSort::Reach => found.sort_by_cached_key(|listing| {
            (
                listing.capabilities.len() + listing.network.len(),
                listing.name.to_lowercase(),
            )
        }),
    }
    found
}

/// A listing's small line: who made it and what it's tagged.
#[cfg(feature = "plugins")]
fn byline(listing: &Listing) -> String {
    let mut line = String::new();
    if !listing.author.trim().is_empty() {
        line.push_str("by ");
        line.push_str(listing.author.trim());
    }
    let tags: Vec<&str> = listing
        .tags
        .iter()
        .map(|tag| tag.trim())
        .filter(|tag| !tag.is_empty())
        .collect();
    if !tags.is_empty() {
        if !line.is_empty() {
            line.push_str(" \u{b7} ");
        }
        line.push_str(&tags.join(", "));
    }
    line
}

/// What a plugin can do, in the few kinds a row has an icon for.
#[cfg(feature = "plugins")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Reads,
    Sends,
    Network,
    Sound,
    Camera,
    Files,
}

#[cfg(feature = "plugins")]
impl Reach {
    const ALL: [Reach; 6] = [
        Reach::Reads,
        Reach::Sends,
        Reach::Network,
        Reach::Sound,
        Reach::Camera,
        Reach::Files,
    ];

    /// The kind a capability is, if it is one of these.
    fn of(capability: &str) -> Option<Reach> {
        Some(match capability {
            "messages.read" | "messages.search" | "messages.retain" | "drafts.read"
            | "media.read" => Reach::Reads,
            "messages.send"
            | "messages.send.background"
            | "messages.send.agent"
            | "messages.attach"
            | "messages.intercept"
            | "uploads.intercept" => Reach::Sends,
            "network" | "net.any" | "net.socket" | "net.listen" | "images.web" | "oauth.login" => {
                Reach::Network
            }
            "voice.camera" | "voice.screen" => Reach::Camera,
            "audio.play" | "audio.speak" | "microphone" | "voice.control" | "sounds.replace"
            | "voice.soundboard" => Reach::Sound,
            "files.save" | "files.open" | "fs.folder" | "fs.full" => Reach::Files,
            other if other.starts_with("network.local:") => Reach::Network,
            _ => return None,
        })
    }

    fn icon(self) -> crate::pictures::Icon {
        use crate::pictures::Icon;
        match self {
            Reach::Reads => Icon::Eye,
            Reach::Sends => Icon::Send,
            Reach::Network => Icon::Globe,
            Reach::Sound => Icon::Volume,
            Reach::Camera => Icon::Video,
            Reach::Files => Icon::File,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Reach::Reads => "Messages",
            Reach::Sends => "Sending",
            Reach::Network => "Network",
            Reach::Sound => "Sound and voice",
            Reach::Camera => "Camera and screen",
            Reach::Files => "Files",
        }
    }
}

/// One kind of what a plugin can do: its words, one line each as the review
/// says them, and whether any is in the danger tone.
#[cfg(feature = "plugins")]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Reaches {
    reach: Reach,
    lines: Vec<String>,
    /// The lines in the danger tone, which the review draws in red.
    danger_lines: Vec<String>,
    danger: bool,
}

/// The kinds a plugin's permissions fall in, in a fixed order, with the
/// review's own sentence for each permission (`page::capability`) and a line
/// for each host it connects to.
#[cfg(feature = "plugins")]
fn reaches_of(capabilities: &[String], network: &[String]) -> Vec<Reaches> {
    let mut found = Vec::new();
    for reach in Reach::ALL {
        let mut lines: Vec<String> = Vec::new();
        let mut danger_lines: Vec<String> = Vec::new();
        for name in capabilities {
            if Reach::of(name) != Some(reach) {
                continue;
            }
            let (words, tone) = page::capability(name);
            if tone == Tone::Danger && !danger_lines.contains(&words) {
                danger_lines.push(words.clone());
            }
            if !lines.contains(&words) {
                lines.push(words);
            }
        }
        let danger = !danger_lines.is_empty();
        if reach == Reach::Network {
            lines.extend(network.iter().map(|host| format!("Connects to {host}")));
        }
        if !lines.is_empty() {
            found.push(Reaches {
                reach,
                lines,
                danger_lines,
                danger,
            });
        }
    }
    found
}

/// The review's sentence for each powerful permission, which are marked in
/// red with a box to tick at install: here, a warning chip's tooltip.
#[cfg(feature = "plugins")]
fn powerful_lines(capabilities: &[String]) -> Vec<String> {
    powerful_of(capabilities)
        .into_iter()
        .filter(|capability| capability.is_powerful())
        .map(|capability| page::capability(capability.as_str()).0)
        .collect()
}

/// `content` with a tooltip of `lines` under it, in the window's tooltip look.
#[cfg(feature = "plugins")]
fn with_tip<'a>(
    theme: &Theme,
    content: impl Into<Element<'a, Message>>,
    title: &'a str,
    lines: &[String],
) -> Element<'a, Message> {
    let mut words = column![text(title).size(13).font(BOLD).color(theme.text)].spacing(2);
    for line in lines {
        words = words.push(text(line.clone()).size(13).color(theme.text));
    }
    let tip = container(words)
        .padding([8, 10])
        .max_width(300)
        .style(controls::tip_style(theme));
    iced::widget::tooltip(
        content.into(),
        controls::tip_wrap(theme, tip),
        iced::widget::tooltip::Position::Bottom,
    )
    .gap(6)
    .into()
}

/// A marketplace entry as the window draws it: what a row or a card says,
/// owned so a card grid can be drawn again at each width it is given.
#[cfg(feature = "plugins")]
#[derive(Clone)]
struct Tile {
    id: String,
    name: String,
    byline: String,
    description: String,
    icon: Option<iced::widget::image::Handle>,
    installed: bool,
    /// The version it would update to, when it's installed and the registry
    /// lists a newer one.
    update: Option<String>,
    /// What it asks for, which its row or card shows as small icons.
    capabilities: Vec<String>,
    network: Vec<String>,
    /// Whether it is on, which an installed one's switch shows.
    enabled: bool,
    /// Where its install or update is, while one is on its way.
    progress: Option<Progress>,
    /// The box beside it while the list is in pick mode: `Some(ticked)` for
    /// a plugin that can be ticked.
    picking: Option<bool>,
    /// The list is in pick mode, so one with no box keeps the room for it
    /// and the icons line up.
    selecting: bool,
}

#[cfg(feature = "plugins")]
impl Tile {
    /// Its icon, or its first letter on the raised ground while the picture
    /// isn't here (or it has none).
    fn face<'a>(&self, theme: &Theme) -> Element<'a, Message> {
        face(theme, self.icon.as_ref(), &self.name, ICON)
    }

    /// Why its last install didn't go in, where its description would be.
    fn failure(&self) -> Option<String> {
        match &self.progress {
            Some(Progress::Failed(why)) => Some(format!("Couldn't install: {why}")),
            _ => None,
        }
    }

    /// Its box, ticked or not, which a click ticks (with Shift, the range).
    fn pick_box<'a>(&self, look: crate::look::Look<'a>) -> Option<Element<'a, Message>> {
        let ticked = self.picking?;
        Some(
            button(look.checkbox(ticked, false))
                .padding(0)
                .on_press(plugin_message(PluginEvent::Pick(self.id.clone())))
                .style(controls::ink_style(Color::TRANSPARENT, Color::TRANSPARENT))
                .into(),
        )
    }

    /// What it can do as small icons, each with its words in a tooltip, and a
    /// chip in the danger tone when a permission is a powerful one.
    fn icons<'a>(&self, look: crate::look::Look<'a>) -> Option<Element<'a, Message>> {
        let theme = look.theme;
        let mut strip = row![].spacing(6).align_y(Alignment::Center);
        let mut any = false;
        for kind in reaches_of(&self.capabilities, &self.network) {
            let ink = if kind.danger {
                theme.danger
            } else {
                theme.muted
            };
            strip = strip.push(with_tip(
                theme,
                container(look.glyph(kind.reach.icon(), 16, ink)),
                kind.reach.title(),
                &kind.lines,
            ));
            any = true;
        }
        let powerful = powerful_lines(&self.capabilities);
        if !powerful.is_empty() {
            let chip = row![
                look.glyph(crate::pictures::Icon::TriangleAlert, 12, theme.danger),
                text("Powerful").size(11).font(BOLD).color(theme.danger),
            ]
            .spacing(4)
            .align_y(Alignment::Center);
            strip = strip.push(with_tip(
                theme,
                chip,
                "Asks for a powerful permission",
                &powerful,
            ));
            any = true;
        }
        any.then(|| strip.into())
    }

    /// Update, Installed with its switch (the button opens the plugin's own
    /// page) or Install; while one is on its way, what it is doing, which
    /// nothing is pressed on.
    fn action<'a>(&self, theme: &Theme) -> Element<'a, Message> {
        let updating = self.update.is_some();
        let busy = match &self.progress {
            Some(Progress::Fetching) => Some(if updating {
                "Updating\u{2026}"
            } else {
                "Fetching\u{2026}"
            }),
            Some(Progress::Waiting) => Some("Reviewing\u{2026}"),
            Some(Progress::Installing) => Some(if updating {
                "Updating\u{2026}"
            } else {
                "Installing\u{2026}"
            }),
            _ => None,
        };
        if let Some(label) = busy {
            return controls::action(theme, label, ActionKind::Plain, None)
                .small()
                .into();
        }
        if updating {
            controls::action(
                theme,
                "Update",
                ActionKind::Primary,
                Some(plugin_message(PluginEvent::Update(self.id.clone()))),
            )
            .small()
            .into()
        } else if self.installed {
            row![
                controls::action(
                    theme,
                    "Installed",
                    ActionKind::Plain,
                    Some(plugin_message(PluginEvent::Open(self.id.clone()))),
                )
                .small(),
                form::toggle(
                    theme,
                    self.enabled,
                    Some(plugin_message(PluginEvent::SetEnabled {
                        id: self.id.clone(),
                        enabled: !self.enabled,
                    })),
                ),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        } else {
            controls::action(
                theme,
                "Install",
                ActionKind::Primary,
                Some(plugin_message(PluginEvent::Install(self.id.clone()))),
            )
            .small()
            .into()
        }
    }

    /// A row: its icon, its name with who made it and its tags beside it,
    /// one line of what it is cut with an ellipsis, and its button at the
    /// end. The whole description is in the review the button opens.
    fn row<'a>(&self, look: crate::look::Look<'a>) -> Element<'a, Message> {
        let theme = look.theme;
        let name = text(self.name.clone())
            .size(15)
            .font(BOLD)
            .color(theme.text)
            .wrapping(text::Wrapping::None);
        let mut head = row![name].spacing(8).align_y(Alignment::Center);
        if let Some(version) = &self.update {
            head = head.push(
                text(format!("UPDATE {version}"))
                    .size(11)
                    .font(BOLD)
                    .color(theme.accent)
                    .wrapping(text::Wrapping::None),
            );
        }
        if !self.byline.is_empty() {
            head = head.push(
                crate::elide::elide(self.byline.clone())
                    .size(12)
                    .color(theme.muted),
            );
        }
        if let Some(icons) = self.icons(look) {
            head = head.push(icons);
        }
        let mut words = column![head].spacing(2).width(Length::Fill);
        if let Some(why) = self.failure() {
            words = words.push(crate::elide::elide(why).size(13).color(theme.danger));
        } else if !self.description.is_empty() {
            words = words.push(
                crate::elide::elide(self.description.clone())
                    .size(13)
                    .color(theme.secondary),
            );
        }
        let mut lead = row![].spacing(12).align_y(Alignment::Center);
        if let Some(pick) = self.pick_box(look) {
            lead = lead.push(pick);
        } else if self.selecting {
            lead = lead.push(Space::new().width(BOX));
        }
        list_row_at(
            lead.push(self.face(theme)).push(words),
            Some(self.action(theme)),
            MARKET_ACTIONS,
        )
    }

    /// A card, as the themes marketplace's: its icon and name with who made
    /// it, two lines of what it is, and its button, on the sidebar's ground.
    /// `words` is the room the description has.
    fn card<'a>(&self, look: crate::look::Look<'a>, words: f32) -> Element<'a, Message> {
        let theme = look.theme;
        let mut head = row![].spacing(10).align_y(Alignment::Center);
        if let Some(pick) = self.pick_box(look) {
            head = head.push(pick);
        } else if self.selecting {
            head = head.push(Space::new().width(BOX));
        }
        let head = head.push(self.face(theme)).push(
            column![
                crate::elide::elide(self.name.clone())
                    .size(15)
                    .font(BOLD)
                    .color(theme.text),
                match &self.update {
                    Some(version) => crate::elide::elide(format!("Update to {version}"))
                        .size(12)
                        .font(BOLD)
                        .color(theme.accent),
                    None => crate::elide::elide(self.byline.clone())
                        .size(12)
                        .color(theme.muted),
                },
            ]
            .spacing(2)
            .width(Length::Fill),
        );
        let failure = self.failure();
        let description = container(
            text(super::super::theme_page::two_lines(
                failure.as_deref().unwrap_or(&self.description),
                words,
            ))
            .size(13)
            .line_height(iced::widget::text::LineHeight::Absolute(18.0.into()))
            .color(if failure.is_some() {
                theme.danger
            } else {
                theme.secondary
            }),
        )
        .height(36)
        .clip(true);
        super::super::theme_page::card(
            theme,
            false,
            container(
                column![
                    head,
                    description,
                    row![
                        container(self.action(theme)).width(Length::Fill),
                        self.icons(look).unwrap_or_else(|| Space::new().into()),
                    ]
                    .align_y(Alignment::Center),
                ]
                .spacing(8),
            )
            .padding(12)
            .into(),
        )
    }
}

/// What an install is doing, from fetching to its review.
#[cfg(feature = "plugins")]
fn find_status<'a>(theme: &Theme, find: &Find) -> Vec<Element<'a, Message>> {
    match find {
        Find::Idle => Vec::new(),
        Find::Fetching { url, step } => {
            vec![form::note(theme, format!("{url}\n{}", step_text(*step)))]
        }
        Find::Failed { url, error } => vec![form::note(
            theme,
            format!("{url}\n{}", fetch_error_text(error)),
        )],
        Find::Installing { name } => vec![form::note(theme, format!("Installing {name}..."))],
        // A review is a dialog over the page (`modals`), not a part of it.
        Find::Review(_) => Vec::new(),
    }
}

#[cfg(feature = "plugins")]
fn step_text(step: Step) -> &'static str {
    step.text()
}

#[cfg(feature = "plugins")]
fn fetch_error_text(error: &FetchError) -> String {
    error.text()
}

/// One permission, and what revoking it takes away.
#[cfg(feature = "plugins")]
fn permission_row<'a>(theme: &Theme, plugin: &Installed, line: page::Line) -> Element<'a, Message> {
    let id = plugin.id.clone();
    let words = text(line.text)
        .size(14)
        .font(if matches!(line.tone, Tone::Strong | Tone::Danger) {
            crate::fonts::MEDIUM
        } else {
            iced::Font::DEFAULT
        })
        .color(tone_colour(theme, line.tone))
        .width(Length::Fill);
    let revoke = line.permission.map(|permission| {
        controls::action(
            theme,
            "Revoke",
            ActionKind::Plain,
            Some(plugin_message(PluginEvent::Revoke { id, permission })),
        )
        .small()
        .into()
    });
    list_row(words, revoke)
}

/// How wide a list's column of row actions is: Revoke, Details and the like
/// all fit, so they line up down the list whatever the words beside them.
#[cfg(feature = "plugins")]
const ACTIONS: f32 = 120.0;

/// How wide the box a pick mode puts on a row is (`Look::checkbox`).
#[cfg(feature = "plugins")]
const BOX: f32 = 18.0;

/// How wide a marketplace row's action column is: Installed and its switch.
#[cfg(feature = "plugins")]
const MARKET_ACTIONS: f32 = 140.0;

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

/// How wide the marketplace's Tags and Sort drop-downs are.
#[cfg(feature = "plugins")]
const TAGS_WIDTH: f32 = 150.0;
#[cfg(feature = "plugins")]
const SORT_WIDTH: f32 = 180.0;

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
fn labelled<'a>(theme: &Theme, label: &'a str, what: &'a str) -> Element<'a, Message> {
    column![
        text(label).size(15).color(theme.text),
        form::note(theme, what),
    ]
    .spacing(4)
    .width(Length::Fill)
    .into()
}

/// Where a plugin came from, as a short line beside its version: the host of
/// the URL it was installed from, the marketplace, or a folder. A `file://`
/// source is a folder on this computer, whether Load folder or the URL field
/// named it: it has no host to show.
#[cfg(feature = "plugins")]
fn installed_from(plugin: &Installed) -> String {
    match plugin.origin {
        Origin::Marketplace => "From the marketplace".to_owned(),
        Origin::Folder => "Loaded from a folder".to_owned(),
        Origin::Url
            if plugin
                .source
                .get(..7)
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file://")) =>
        {
            "Loaded from a folder".to_owned()
        }
        Origin::Url => {
            let host = plugin
                .source
                .split_once("://")
                .map_or(plugin.source.as_str(), |(_, rest)| rest)
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default()
                .rsplit('@')
                .next()
                .unwrap_or_default();
            if host.is_empty() {
                "Installed from a URL".to_owned()
            } else {
                format!("Installed from {host}")
            }
        }
    }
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

    fn listing(kind: page::Kind, category: &str) -> Listing {
        Listing {
            kind,
            category: category.to_owned(),
            ..Listing::default()
        }
    }

    /// A listing's small line says who made it and what it's tagged, and
    /// leaves out what it hasn't.
    #[test]
    fn a_listings_small_line_has_its_author_and_tags() {
        let mut listing = Listing {
            author: " Ada ".into(),
            tags: vec!["chat".into(), " ".into(), "filtering".into()],
            ..Listing::default()
        };
        assert_eq!(byline(&listing), "by Ada \u{b7} chat, filtering");
        listing.tags.clear();
        assert_eq!(byline(&listing), "by Ada");
        listing.author.clear();
        listing.tags = vec!["fun".into()];
        assert_eq!(byline(&listing), "fun");
        listing.tags.clear();
        assert_eq!(byline(&listing), "");
    }

    /// Cards go as many across as the page has room for, from one in a narrow
    /// window to three, and each card's description has the room of the
    /// card's width.
    #[test]
    fn the_marketplaces_cards_go_across_as_far_as_the_room_goes() {
        assert_eq!(card_columns(0.0), 1);
        assert_eq!(card_columns(CARD_MIN - 1.0), 1);
        assert_eq!(card_columns(2.0 * CARD_MIN + CARD_GAP - 1.0), 1);
        assert_eq!(card_columns(2.0 * CARD_MIN + CARD_GAP), 2);
        assert_eq!(card_columns(3.0 * CARD_MIN + 2.0 * CARD_GAP), 3);
        assert_eq!(card_columns(4000.0), CARD_MOST);
        // Two cards in 500: 244 each, less the edge and the padding.
        assert_eq!(card_words(500.0), 244.0 - 26.0);
        assert!(card_words(0.0) >= 0.0);
    }

    fn tagged(
        kind: page::Kind,
        category: &str,
        name: &str,
        author: &str,
        tags: &[&str],
    ) -> Listing {
        Listing {
            name: name.into(),
            author: author.into(),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            ..listing(kind, category)
        }
    }

    fn named(found: Vec<&Listing>) -> Vec<String> {
        found
            .into_iter()
            .map(|listing| listing.name.clone())
            .collect()
    }

    /// The tags are the plugins' tags and categories as one list, once each
    /// whatever the case, the most carried first, and a theme carries none.
    #[test]
    fn the_marketplaces_tags_are_the_plugins_tags_and_categories_once_each() {
        let listings = [
            tagged(page::Kind::Plugin, "Chat", "A", "x", &["fun", "chat"]),
            tagged(page::Kind::Plugin, "Tools", "B", "x", &["Fun", " "]),
            tagged(page::Kind::Theme, "Dark", "C", "x", &["fun", "dark"]),
            tagged(page::Kind::Plugin, "chat", "D", "x", &[]),
        ];
        let tags = tags_of(&listings);
        let said: Vec<(&str, usize)> = tags
            .iter()
            .map(|tag| (tag.key.as_str(), tag.count))
            .collect();
        assert_eq!(said, [("chat", 2), ("fun", 2), ("tools", 1)]);
        assert_eq!(tags[0].label, "Chat");
        assert_eq!(
            tags[1].label, "Fun",
            "fun and Fun are one tag, said one way"
        );
        // Those on come first, the rest as they were.
        let on: BTreeSet<String> = ["tools".to_owned()].into();
        let order: Vec<&str> = tags_in_order(&tags, &on)
            .into_iter()
            .map(|tag| tag.key.as_str())
            .collect();
        assert_eq!(order, ["tools", "chat", "fun"]);
        let none = BTreeSet::new();
        let order: Vec<&str> = tags_in_order(&tags, &none)
            .into_iter()
            .map(|tag| tag.key.as_str())
            .collect();
        assert_eq!(order, ["chat", "fun", "tools"]);
    }

    /// The list and the cards show the same plugins: those with any tag on
    /// (or every one with none on) that the search finds, in the order chosen,
    /// never a theme.
    #[test]
    fn the_marketplace_lists_the_plugins_with_any_tag_on_and_the_search() {
        let listings = [
            tagged(
                page::Kind::Plugin,
                "Chat",
                "Word Filter",
                "Zed",
                &["filtering"],
            ),
            tagged(page::Kind::Theme, "Chat", "Dusk", "Ada", &[]),
            tagged(page::Kind::Plugin, "Tools", "Timer", "Ada", &[]),
            tagged(page::Kind::Plugin, "Chat", "Pronouns", "Bea", &["people"]),
        ];
        let on = |tags: &[&str]| -> BTreeSet<String> {
            tags.iter().map(|tag| (*tag).to_owned()).collect()
        };
        let find = |tags: &[&str], query: &str, sort| {
            named(matching_listings(&listings, &on(tags), query, sort))
        };
        let by_name = MarketSort::Name;
        assert_eq!(find(&[], "", by_name), ["Pronouns", "Timer", "Word Filter"]);
        assert_eq!(find(&["chat"], "", by_name), ["Pronouns", "Word Filter"]);
        // Any of them, not all.
        assert_eq!(
            find(&["people", "tools"], "", by_name),
            ["Pronouns", "Timer"]
        );
        assert_eq!(find(&["chat"], "PEOPLE", by_name), ["Pronouns"]);
        // A tag no plugin has leaves every one.
        assert_eq!(find(&["gone"], "", by_name).len(), 3);
        assert!(find(&[], "dusk", by_name).is_empty());
        assert_eq!(
            find(&[], "", MarketSort::Author),
            ["Timer", "Pronouns", "Word Filter"]
        );
        let mut reaching = listings.clone();
        reaching[0].capabilities = vec!["messages.read".into()];
        reaching[3].network = vec!["a.example".into(), "b.example".into()];
        assert_eq!(
            named(matching_listings(
                &reaching,
                &on(&[]),
                "",
                MarketSort::Reach
            )),
            ["Timer", "Word Filter", "Pronouns"]
        );
        assert_eq!(MarketSort::of("author"), MarketSort::Author);
        assert_eq!(MarketSort::of("nonsense"), MarketSort::Name);
    }

    /// What an element draws, found by its words.
    fn finds(element: Element<'_, Message>, words: &str) -> bool {
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(700.0, 400.0),
            element,
        );
        ui.find(words).is_ok()
    }

    fn with_update(adds: &[&str], changes: &str) -> Installed {
        Installed {
            id: "com.example.word-filter".into(),
            name: "Word Filter".into(),
            version: "1.0.0".into(),
            enabled: true,
            update: Some(page::Update {
                version: "1.1.0".into(),
                changes: changes.into(),
                adds: adds.iter().map(|add| (*add).to_owned()).collect(),
            }),
            ..Installed::default()
        }
    }

    /// An update to the version already installed is another module: the row
    /// says it is a new build rather than "1.0.0 to 1.0.0".
    #[test]
    fn an_update_to_the_same_version_says_new_build() {
        let (app, _data) = crate::tests::preview();
        let mut plugin = with_update(&[], "");
        plugin.update.as_mut().expect("an update").version = "1.0.0".into();
        let row = installed_row(app.look(), &plugin, false, None);
        assert!(finds(row, "UPDATE"));
        let row = installed_row(app.look(), &plugin, false, None);
        assert!(finds(row, "New build"));
        let row = installed_row(app.look(), &plugin, false, None);
        assert!(!finds(row, "1.0.0 to 1.0.0"));
        let update = plugin.update.as_ref().expect("an update");
        assert_eq!(update_target(&plugin.version, update), "new build");
    }

    /// A plugin with an update says so on its row, from which version to which
    /// and what changed, offers Update, and says when it will ask first.
    #[test]
    fn a_plugin_with_an_update_says_so_and_offers_it() {
        let (app, _data) = crate::tests::preview();
        let row = |plugin: &Installed| installed_row(app.look(), plugin, false, None);
        let plugin = with_update(&[], "Hides whole phrases.");
        for words in ["UPDATE", "1.0.0 to 1.1.0", "Hides whole phrases.", "Update"] {
            assert!(finds(row(&plugin), words), "{words}");
        }
        assert!(
            !finds(
                row(&plugin),
                "It asks for more than it had, so you review it first."
            ),
            "nothing new asked"
        );
        let more = with_update(&["net.any"], "");
        assert!(finds(
            row(&more),
            "It asks for more than it had, so you review it first."
        ));
        let current = Installed {
            update: None,
            ..plugin
        };
        assert!(!finds(row(&current), "Update"));
        assert!(!finds(row(&current), "UPDATE"));
    }

    /// Update all is offered for the updates that ask for nothing new, counts
    /// them, and says how many the rows have to do.
    #[test]
    fn update_all_counts_the_updates_that_ask_for_nothing_new() {
        let (app, _data) = crate::tests::preview();
        let theme = app.look().theme;
        let plugins = vec![
            with_update(&[], ""),
            with_update(&["net.any"], ""),
            with_update(&[], ""),
            Installed::default(),
        ];
        assert_eq!(updates_counted(&plugins), (3, 2));
        assert_eq!(updates_counted(&plugins[3..]), (0, 0));
        assert!(updates_banner(theme, &plugins[3..]).is_none());
        let banner = |plugins: &[Installed]| updates_banner(theme, plugins).expect("a banner");
        assert!(finds(banner(&plugins), "Update all (2)"));
        assert!(finds(
            banner(&plugins),
            "3 updates available \u{b7} 1 to review"
        ));
        let one = [with_update(&[], "")];
        assert!(finds(banner(&one), "1 update available"));
        // With every update asking for more there is nothing for it to do.
        let asking = [with_update(&["net.any"], "")];
        assert!(!finds(banner(&asking), "Update all (0)"));
    }

    /// The marketplace's row and card for a plugin with an update offer
    /// Update, not Installed, and name the version.
    #[test]
    fn a_marketplace_entry_with_an_update_offers_update() {
        let (app, _data) = crate::tests::preview();
        let tile = |installed: bool, update: Option<&str>| Tile {
            id: "com.example.word-filter".into(),
            name: "Word Filter".into(),
            byline: "by Ada".into(),
            description: "Hides words.".into(),
            icon: None,
            installed,
            update: update.map(str::to_owned),
            capabilities: Vec::new(),
            network: Vec::new(),
            enabled: false,
            progress: None,
            picking: None,
            selecting: false,
        };
        let newer = tile(true, Some("1.1.0"));
        assert!(finds(newer.row(app.look()), "Update"));
        assert!(finds(newer.row(app.look()), "UPDATE 1.1.0"));
        assert!(!finds(newer.row(app.look()), "Installed"));
        assert!(finds(newer.card(app.look(), 200.0), "Update"));
        assert!(finds(newer.card(app.look(), 200.0), "Update to 1.1.0"));
        assert!(finds(tile(true, None).row(app.look()), "Installed"));
        assert!(finds(tile(false, None).row(app.look()), "Install"));
    }

    /// The camera and the screen are a kind of their own, in the danger tone
    /// line by line; `network` is the network's.
    #[test]
    fn the_camera_and_the_screen_are_a_red_kind_of_their_own() {
        let caps = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        let kinds = reaches_of(
            &caps(&["voice.control", "voice.camera", "voice.screen", "network"]),
            &[],
        );
        let said: Vec<Reach> = kinds.iter().map(|kind| kind.reach).collect();
        assert_eq!(said, [Reach::Network, Reach::Sound, Reach::Camera]);
        let camera = &kinds[2];
        assert!(camera.danger);
        assert_eq!(camera.lines, camera.danger_lines, "every line in red");
        assert_eq!(camera.lines.len(), 2);
        assert!(!kinds[1].danger, "the microphone and speakers' line isn't");
    }

    /// A row's icons are the kinds of what a plugin can do, each with the
    /// review's own sentences, and a plugin with a powerful permission has a
    /// chip that says so.
    #[test]
    fn a_plugins_permissions_fall_in_a_few_kinds_with_the_reviews_words() {
        let caps = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        assert!(reaches_of(&caps(&["storage", "servers.read"]), &[]).is_empty());
        let kinds = reaches_of(
            &caps(&[
                "messages.read",
                "messages.send",
                "files.save",
                "audio.play",
                "net.any",
            ]),
            &["api.example.com".to_owned()],
        );
        let said: Vec<Reach> = kinds.iter().map(|kind| kind.reach).collect();
        assert_eq!(
            said,
            [
                Reach::Reads,
                Reach::Sends,
                Reach::Network,
                Reach::Sound,
                Reach::Files
            ]
        );
        assert_eq!(kinds[0].lines, ["Reads your messages"]);
        assert_eq!(
            kinds[2].lines,
            [
                "Can send your data to any website".to_owned(),
                "Connects to api.example.com".to_owned()
            ]
        );
        assert!(
            kinds[2].danger && !kinds[0].danger,
            "net.any is in the danger tone"
        );
        // Only the powerful tier gets the chip, and with the review's sentence.
        assert!(powerful_lines(&caps(&["messages.read", "profile.write"])).is_empty());
        assert_eq!(
            powerful_lines(&caps(&["messages.read", "fs.full"])),
            ["Reads every file in your home folder or disk"]
        );
    }

    /// The row and the card show a plugin's kinds, as a tooltip each, and the
    /// chip for a powerful one; a plugin that asks for none shows none.
    #[test]
    fn a_row_and_a_card_show_what_a_plugin_can_do() {
        let (app, _data) = crate::tests::preview();
        let tile = |capabilities: &[&str]| Tile {
            id: "com.example.word-filter".into(),
            name: "Word Filter".into(),
            byline: "by Ada".into(),
            description: "Hides words.".into(),
            icon: None,
            installed: false,
            update: None,
            capabilities: capabilities.iter().map(|name| (*name).to_owned()).collect(),
            network: Vec::new(),
            enabled: false,
            progress: None,
            picking: None,
            selecting: false,
        };
        let plain = tile(&["storage"]);
        assert!(plain.icons(app.look()).is_none());
        assert!(!finds(plain.row(app.look()), "Powerful"));
        let risky = tile(&["messages.read", "fs.full"]);
        assert!(risky.icons(app.look()).is_some());
        assert!(finds(risky.row(app.look()), "Powerful"));
        assert!(finds(risky.card(app.look(), 200.0), "Powerful"));
        assert!(!finds(tile(&["messages.read"]).row(app.look()), "Powerful"));
    }

    /// An update's review says from which version to which, and what the
    /// registry says changed when it says.
    #[test]
    fn a_suspended_plugin_offers_restart_and_its_page() {
        let (app, _data) = crate::tests::preview();
        let plugin = Installed {
            id: "com.example.hog".into(),
            name: "Hog".into(),
            version: "1.0.0".into(),
            enabled: true,
            status: page::Status::Suspended(page::Suspension::OutOfMemory),
            ..Installed::default()
        };
        let finds = |element: Element<'_, Message>, words: &str| {
            let mut ui = iced_test::Simulator::with_size(
                iced::Settings::default(),
                iced::Size::new(700.0, 200.0),
                element,
            );
            ui.find(words).is_ok()
        };
        let row = || installed_row(app.look(), &plugin, true, None);
        for words in ["Hog", "Restart", "Settings", "Details", "Version 1.0.0"] {
            assert!(finds(row(), words), "{words}");
        }
        let running = Installed {
            status: page::Status::Idle,
            ..plugin.clone()
        };
        let row = installed_row(app.look(), &running, false, None);
        let mut ui = iced_test::Simulator::with_size(
            iced::Settings::default(),
            iced::Size::new(700.0, 200.0),
            row,
        );
        assert!(ui.find("Restart").is_err(), "only after a suspension");
        assert!(ui.find("Settings").is_err(), "only with a page");
    }

    /// A plugin's page says where it came from: a folder on this computer
    /// (Load folder, or a `file://` address) is a folder, not a URL.
    #[test]
    fn a_folder_plugin_says_it_was_loaded_from_a_folder() {
        let from = |origin, source: &str| {
            installed_from(&Installed {
                origin,
                source: source.to_owned(),
                ..Installed::default()
            })
        };
        assert_eq!(
            from(Origin::Url, "file:///home/someone/extras"),
            "Loaded from a folder"
        );
        assert_eq!(
            from(Origin::Url, "FILE:///C:/plugins/extras"),
            "Loaded from a folder"
        );
        assert_eq!(
            from(Origin::Folder, "/home/someone/extras"),
            "Loaded from a folder"
        );
        assert_eq!(
            from(Origin::Url, "https://github.com/someone/extras"),
            "Installed from github.com"
        );
        assert_eq!(from(Origin::Url, ""), "Installed from a URL");
        assert_eq!(from(Origin::Marketplace, ""), "From the marketplace");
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
