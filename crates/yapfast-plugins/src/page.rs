//! What Settings → Plugins shows, and what it asks for: the seam between the
//! page and the plugin runtime.
//!
//! The runtime keeps a [`View`] current and answers each [`Request`], through
//! [`Source`]. The page reads the view only while it's open, and builds its
//! rows from it then, so a closed page holds nothing. Until the runtime
//! exists, [`Fixture`] stands in for it in `--preview` and in tests, and
//! [`Unavailable`] everywhere else.

use std::fmt::Write as _;
use std::{path::PathBuf, sync::Arc};

use super::settings::{Edit, Form};
use yapfast_plugin_api::capability::Capability;

/// The default 16 MiB heap cap, expressed in 64 KiB units.
pub const DEFAULT_PAGES: u32 = 256;

/// Everything the page shows.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub helper: Helper,
    /// The installed plugins, in the order they're listed.
    pub installed: Vec<Installed>,
    pub hook_orders: Arc<[super::registry::HookOrder]>,
    pub catalog: Catalog,
    /// Installing from a git URL, or the review of a marketplace entry that
    /// is open.
    pub find: Find,
    /// Where each marketplace install or update stands, by plugin id: they
    /// run side by side, and a row says its own.
    pub progress: std::collections::BTreeMap<String, Progress>,
    /// The installs a selection asked for in one go, and how each ended.
    pub bulk: Option<Bulk>,
    pub advanced: Advanced,
    /// The plugins that were on when "Turn all plugins off" was pressed, by
    /// id, which "Turn them back on" restores; empty when nothing is
    /// remembered.
    pub all_off: Vec<String>,
    /// Bringing plugins over from another client: what was read, only once
    /// the person asked, and how the bringing went.
    pub bring: BringView,
}

/// Bringing plugins over from another client, as the page shows it. Nothing
/// here exists until the person asks: no folder is looked in on its own.
#[derive(Clone, Debug, Default)]
pub struct BringView {
    /// The clients found when the person asked to look, or the one in the
    /// folder they chose; `None` until then.
    pub found: Option<Arc<[crate::bring::Found]>>,
    /// Why the folder they chose gave nothing.
    pub problem: Option<String>,
    pub run: BringRun,
}

/// Bringing the plugins the person ticked.
#[derive(Clone, Debug, Default)]
pub enum BringRun {
    #[default]
    Idle,
    /// `done` of `total`, `name` being the one under way.
    Working {
        done: usize,
        total: usize,
        name: String,
    },
    /// What came over and what didn't, one line each.
    Done(Arc<[Brought]>),
}

/// One plugin to bring: the port to install and turn on, and the settings its
/// import map made of theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BringItem {
    /// The marketplace entry.
    pub id: String,
    pub name: String,
    /// What the other client called it.
    pub theirs: String,
    /// Our settings, by key, still to be checked by each setting's rules.
    pub settings: std::collections::BTreeMap<String, serde_json::Value>,
    /// Their settings no map names, and those a map couldn't read.
    pub unknown: Vec<String>,
}

/// How one plugin came over.
#[derive(Clone, Debug, PartialEq)]
pub struct Brought {
    pub id: String,
    pub name: String,
    pub theirs: String,
    /// Installed (or already there) and on; or why not.
    pub result: Result<(), String>,
    /// It was installed already, so only switched on.
    pub already: bool,
    /// Our settings set from theirs.
    pub applied: Vec<String>,
    /// Ours a value of theirs was given for that the setting refused, and why.
    pub refused: Vec<(String, String)>,
    /// Their settings that didn't come over.
    pub unknown: Vec<String>,
}

impl View {
    pub fn plugin(&self, id: &str) -> Option<&Installed> {
        self.installed.iter().find(|plugin| plugin.id == id)
    }
}

/// The `yapfast-plugins` helper process, which runs while any plugin
/// instance lives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Helper {
    /// No instance lives, so no process does.
    #[default]
    Stopped,
    /// Its memory in bytes, sampled only while the page is open, where this
    /// system reports it.
    Running { memory: Option<u64> },
    /// The helper binary isn't beside Yapfast's. Everything else works.
    Missing,
    /// It crashed three times in a minute, so plugins stay off until
    /// Yapfast starts again.
    Crashed,
}

/// An installed plugin.
#[derive(Clone, Debug, Default)]
pub struct Installed {
    /// Reverse-DNS, stable forever, as `com.example.word-filter`.
    pub id: String,
    pub name: String,
    pub description: String,
    pub authors: Vec<String>,
    pub version: String,
    /// The icon's own bytes, when its manifest named one and the install kept
    /// it. The page draws its initial instead when this is `None`, so a plugin
    /// without one still has a face in a list that expects one.
    ///
    /// Shared with the page's cache of what it read from disk, so a redraw
    /// copies a pointer rather than the picture.
    pub icon: Option<Arc<[u8]>>,
    pub enabled: bool,
    pub status: Status,
    /// A newer version on its ref; see [`Update`].
    pub update: Option<Update>,
    /// The version kept in `store/` to roll back to.
    pub previous: Option<String>,
    pub origin: Origin,
    pub source: String,
    /// The folder in that repository, empty when its manifest is at the root.
    pub path: String,
    /// The full commit it's pinned to.
    pub commit: String,
    /// The git ref the person chose, or HEAD for the default branch.
    pub reference: String,
    /// Whether the user consented to blocking sends when the plugin fails.
    pub blocks: bool,
    pub license: String,
    /// Capabilities its manifest declares and the user accepted, as
    /// `messages.read`.
    pub capabilities: Vec<String>,
    /// Hosts it may connect to: those its manifest declares, and those the
    /// user answered in the popup.
    pub grants: Vec<Grant>,
    /// Its memory cap, in 64 KiB pages.
    pub memory_pages: u32,
    /// How many of its requests for undeclared hosts were denied without
    /// asking, after three denials this session.
    pub quiet_denials: u32,
    /// Its own settings, from its manifest's `settings`: the form its page
    /// draws, with the values chosen.
    pub settings: Form,
    /// Why its manifest's settings couldn't be used, in the checker's words,
    /// when they couldn't: the page says so where they'd be.
    pub settings_refused: Option<String>,
    /// Its recent log lines, oldest first.
    pub log: Vec<LogLine>,
    /// What its code costs: processor time and calls in the last ten
    /// seconds and since Yapfast started, and its memory.
    pub usage: Usage,
    /// Where it runs: everywhere, unless the person turned it off in some
    /// servers or DMs, or chose the few it runs in.
    pub scope: crate::scopes::Scope,
    /// Its Discord routes that came close to Discord's limits, reached them
    /// or went over this session, the worst first, and how many requests it
    /// made on Discord in all.
    pub rates: Vec<crate::rates::Shown>,
    pub discord_requests: u64,
}

/// What one plugin's code costs, as its row and page show it.
pub use crate::usage::Shown as Usage;

/// What a plugin is doing; see the states in `docs/plugins/interface.md`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Status {
    /// Installed, not enabled.
    #[default]
    Off,
    /// Enabled, with no instance: it starts when something it waits for
    /// happens.
    Idle,
    Running,
    /// Being replaced by a new version, or reloaded from its folder.
    Updating,
    /// It failed once, and stays on: the runtime tries it again on its next
    /// trigger. A load that timed out on a busy machine lands here, which is not
    /// the same as being suspended and is what a person retries by using it.
    Faulted(String),
    /// Stopped for this session, after three failures in a minute.
    Suspended(Suspension),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Suspension {
    /// It went past its memory cap.
    OutOfMemory,
    /// It trapped.
    Crashed,
    /// It ran past its deadline.
    TooSlow,
    /// A plugin it depends on, by name, is off or missing.
    Needs(String),
    /// It failed for a reason only the helper knows, in its own words: an
    /// activation that returned a status, a module that didn't instantiate, an
    /// answer the ABI refused. The sentence comes from the runtime, and the
    /// plugin's log has it too.
    Failed(String),
}

impl Status {
    /// The status as the page words it.
    pub fn text(&self) -> String {
        match self {
            Status::Off => "Off".into(),
            Status::Idle => "Idle".into(),
            Status::Running => "Running".into(),
            Status::Updating => "Updating".into(),
            Status::Faulted(why) => format!("Faulted: {why}"),
            Status::Suspended(Suspension::OutOfMemory) => "Suspended: ran out of memory".into(),
            Status::Suspended(Suspension::Crashed) => "Suspended: kept crashing".into(),
            Status::Suspended(Suspension::TooSlow) => "Suspended: too slow to answer".into(),
            Status::Suspended(Suspension::Needs(name)) => format!("Suspended: needs {name}"),
            Status::Suspended(Suspension::Failed(why)) => format!("Suspended: {why}"),
        }
    }

    /// What is wrong with it, in words that say what happened and not what
    /// the runtime calls it; `None` while nothing is.
    pub fn trouble(&self) -> Option<String> {
        Some(match self {
            Status::Off | Status::Idle | Status::Running | Status::Updating => return None,
            Status::Faulted(why) => format!("Didn't work the last time: {}", first_line(why)),
            Status::Suspended(Suspension::OutOfMemory) => "Stopped: it ran out of memory".into(),
            Status::Suspended(Suspension::Crashed) => "Stopped: it kept crashing".into(),
            Status::Suspended(Suspension::TooSlow) => "Stopped: it took too long to answer".into(),
            Status::Suspended(Suspension::Needs(name)) => {
                format!("Stopped: it needs {name}, which is off or not installed")
            }
            Status::Suspended(Suspension::Failed(why)) => {
                format!("Stopped: {}", first_line(why))
            }
        })
    }

    pub fn tone(&self) -> Tone {
        match self {
            Status::Running => Tone::Success,
            Status::Faulted(_) | Status::Suspended(_) => Tone::Danger,
            Status::Off | Status::Idle | Status::Updating => Tone::Muted,
        }
    }
}

/// What an error says without the calls that led to it, which are in the log.
fn first_line(why: &str) -> &str {
    let line = why.trim().lines().next().unwrap_or_default().trim_end();
    line.strip_prefix("Error: ").unwrap_or(line)
}

/// A newer version of an installed plugin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// What the registry says this version changed, in a line; empty when it
    /// says nothing.
    pub changes: String,
    /// Capabilities it adds, which need the user's consent again: updating
    /// then shows the review, and is otherwise one click.
    pub adds: Vec<String>,
}

/// Where a plugin was installed from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Origin {
    Marketplace,
    #[default]
    Url,
    /// Loaded from a folder, as Advanced → Load folder does: it reloads when
    /// its files change.
    Folder,
}

/// A host a plugin may, or may not, connect to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    /// The host, or a glob as `*.cdn.example.com`.
    pub host: String,
    /// Granted by accepting the install, as its manifest declares it.
    pub declared: bool,
    /// Allowed, or denied, in the popup.
    pub allowed: bool,
    /// Stored in `grants.json`, rather than kept for this session.
    pub remembered: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    /// When, as `14:02:11`.
    pub at: String,
    pub text: String,
    pub error: bool,
}

/// The marketplace's catalog. It's fetched only while the page is open, and
/// dropped when it closes.
#[derive(Clone, Debug, Default)]
pub enum Catalog {
    /// Not asked for since the page opened.
    #[default]
    Unloaded,
    Loading,
    Failed(String),
    /// The listings, held in one `Arc` so that the copy the page draws from
    /// costs a pointer rather than every row.
    Ready(Arc<[Listing]>),
}

/// What a marketplace entry is: the catalog lists plugins and themes
/// together, as `kind` in its entries says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Plugin,
    /// A `theme.json` package: no code and no permissions. This page lists
    /// only plugins; a theme's listing is for the page that installs themes.
    Theme,
}

/// A plugin or a theme in the marketplace.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub kind: Kind,
    pub id: String,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    pub category: String,
    pub tags: Vec<String>,
    /// The address of its icon in the registry repository.
    pub icon: Option<String>,
    /// A maintainer read its source and permissions before listing it.
    pub reviewed: bool,
    pub capabilities: Vec<String>,
    pub network: Vec<String>,
    /// The plugins it ports, and how their settings come over: see
    /// [`crate::bring`].
    pub ported_from: Vec<crate::bring::Original>,
    pub import: Option<Arc<crate::bring::Spec>>,
    /// The page that shows its source at the commit it pins, on its host;
    /// empty when that has none ([`code_page`]).
    pub code: String,
    pub license: String,
    /// What its settings are called, a line each.
    pub setting_labels: Arc<str>,
}

/// The page that shows a plugin's source at the commit it is pinned to, or
/// its repository's on a host whose addresses aren't known here. Empty for a
/// repository that isn't on the web, which has no page to open.
pub fn code_page(repo: &str, path: &str, commit: &str) -> String {
    let Some(rest) = repo.strip_prefix("https://") else {
        return String::new();
    };
    let repo = repo.trim_end_matches('/').trim_end_matches(".git");
    let folder = match rest.split('/').next().unwrap_or_default() {
        "github.com" => "tree",
        "gitlab.com" => "-/tree",
        "codeberg.org" => "src/commit",
        _ => return repo.to_owned(),
    };
    if commit.is_empty() {
        return repo.to_owned();
    }
    let mut page = format!("{repo}/{folder}/{commit}");
    if !path.is_empty() {
        page.push('/');
        page.push_str(path);
    }
    page
}

/// `text` in lower case without its spaces, dashes and underscores, so
/// "call timer", "Call-Timer" and "CallTimer" are one name.
fn squashed(text: &str) -> String {
    text.chars()
        .filter(|each| !each.is_whitespace() && !matches!(each, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

impl Listing {
    /// What it reaches, in short, as `messages, 1 host`.
    pub fn reach(&self) -> String {
        reach(&self.capabilities, &self.network)
    }

    /// Whether `query` is in its name, description, author, category or
    /// tags, or in the name another client has the plugin it ports under,
    /// ignoring case.
    pub fn matches(&self, query: &str) -> bool {
        let lower = query.trim().to_lowercase();
        lower.is_empty()
            || self.named(query)
            || [&self.description, &self.author, &self.category]
                .into_iter()
                .chain(&self.tags)
                .any(|text| text.to_lowercase().contains(&lower))
    }

    /// Whether `query` is in its own name or an original's, however either
    /// is spaced: "call timer" finds CallTimer.
    pub fn named(&self, query: &str) -> bool {
        let query = squashed(query);
        !query.is_empty()
            && std::iter::once(&self.name)
                .chain(self.ported_from.iter().map(|original| &original.name))
                .any(|name| squashed(name).contains(&query))
    }
}

/// Installing a plugin: fetching it, then the review, which asks for
/// consent before anything is stored or run.
#[derive(Clone, Debug, Default)]
pub enum Find {
    #[default]
    Idle,
    Fetching {
        url: String,
        step: Step,
    },
    Failed {
        url: String,
        error: FetchError,
    },
    Review(Box<Review>),
    Installing {
        name: String,
    },
}

/// Where one marketplace install or update stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Its repository is being read.
    Fetching,
    /// Read, and its review waits behind another that is open.
    Waiting,
    /// Said yes to, and being written.
    Installing,
    /// Written. The row then lists it as installed.
    Installed,
    /// Why it wasn't, in words a person reads.
    Failed(String),
}

/// A run of installs started from a selection, and what became of each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bulk {
    pub rows: Vec<BulkRow>,
    /// Each one that goes in is turned on.
    pub turn_on: bool,
}

impl Bulk {
    /// Whether every row has an answer.
    pub fn finished(&self) -> bool {
        self.rows.iter().all(|row| {
            matches!(
                row.state,
                BulkState::Installed | BulkState::Skipped(_) | BulkState::Failed(_)
            )
        })
    }

    /// How many installed, were passed over and failed.
    pub fn counts(&self) -> (usize, usize, usize) {
        let count = |wanted: fn(&BulkState) -> bool| {
            self.rows.iter().filter(|row| wanted(&row.state)).count()
        };
        (
            count(|state| matches!(state, BulkState::Installed)),
            count(|state| matches!(state, BulkState::Skipped(_))),
            count(|state| matches!(state, BulkState::Failed(_))),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkRow {
    pub id: String,
    pub name: String,
    pub state: BulkState,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BulkState {
    Waiting,
    Fetching,
    Installing,
    Installed,
    /// Not tried, and why: already installed, or stopped.
    Skipped(String),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Fetching,
    Checking,
    Compiling,
}

impl Step {
    pub fn text(self) -> &'static str {
        match self {
            Step::Fetching => "Fetching the repository...",
            Step::Checking => "Checking the plugin...",
            Step::Compiling => "Compiling the plugin...",
        }
    }
}

/// Why a URL gave no plugin, each said plainly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// `http`, `ext::` or another scheme than `https`.
    NotHttps,
    Ssh,
    NoManifest,
    /// The module, at this path, is a Git LFS pointer.
    LfsPointer(String),
    /// The manifest isn't one this Yapfast can use, and why.
    BadManifest(String),
    /// Over the 64 MiB fetch cap.
    TooLarge,
    /// Over the 120 s fetch cap.
    TimedOut,
    /// Git's answer, when the host or the repository can't be reached.
    Unreachable(String),
    /// What the marketplace listed and what its repository holds disagree, in
    /// its own words: the commit or the hash of the module changed under the
    /// pin a maintainer reviewed, so nothing was installed.
    Mismatch(String),
    /// The plugin system itself isn't open, in its own words: a run started
    /// with `--no-plugins`, or one that couldn't start. Nothing was fetched.
    Unavailable(String),
}

impl FetchError {
    pub fn text(&self) -> String {
        match self {
            FetchError::NotHttps => "Only https:// addresses can be installed.".into(),
            FetchError::Ssh => {
                "SSH addresses can't be installed. Use the repository's https:// address.".into()
            }
            FetchError::NoManifest => "That repository has no yapfast-plugin.json.".into(),
            FetchError::LfsPointer(path) => {
                format!("{path} is a Git LFS pointer; check in the file itself.")
            }
            FetchError::BadManifest(why) => {
                format!("Its yapfast-plugin.json can't be used: {why}.")
            }
            FetchError::TooLarge => "That repository is over 64 MiB.".into(),
            FetchError::TimedOut => "Fetching that repository took over 2 minutes.".into(),
            FetchError::Unreachable(why) => format!("Couldn't fetch that repository: {why}."),
            FetchError::Mismatch(why) => why.clone(),
            FetchError::Unavailable(why) => why.clone(),
        }
    }
}

/// What a plugin would be, shown before it's installed. Nothing of it has
/// run.
#[derive(Clone, Debug, Default)]
pub struct Review {
    pub id: String,
    pub name: String,
    pub version: String,
    /// Who made it, as the manifest or the marketplace says.
    pub authors: Vec<String>,
    /// What it is, in the manifest's own words and whole: the marketplace's
    /// rows show only a line of it.
    pub description: String,
    /// What the registry says this version changed, for an update's review.
    pub changes: String,
    pub icon: Option<String>,
    pub source: String,
    /// The folder in that repository, empty when the manifest is at its root:
    /// a repository that holds several plugins names one here.
    pub path: String,
    pub commit: String,
    /// It comes from the marketplace, which reviewed it. A URL install is
    /// an *Unreviewed source*.
    pub reviewed: bool,
    pub capabilities: Vec<String>,
    pub network: Vec<String>,
    pub memory_pages: u32,
    pub dependencies: Vec<Dependency>,
    /// Its manifest says `on_failure: "block"`: a message it can't check is
    /// held back rather than sent, which the review says in its own line.
    pub blocks: bool,
    /// The installed version this replaces, when it's an update.
    pub replaces: Option<String>,
    /// What its package carries, such as `Carries 2 pictures and 1 sound,
    /// 412 KiB`, or nothing for a package with no assets.
    pub assets: Option<String>,
    /// Its powerful permissions, a plain sentence each, which the review shows
    /// in red and asks the person to confirm before it installs.
    pub powerful: Vec<String>,
}

/// The capabilities that reach nothing past Yapfast's own window: what a
/// plugin may ask for and still be called one that asks for nothing risky.
const HARMLESS: [&str; 12] = [
    "storage",
    "ui.modify",
    "notifications",
    "clipboard.write",
    "audio.play",
    "window.title",
    "switcher.rank",
    "app.timing",
    "channels.decorate",
    "servers.arrange",
    "keybinds",
    "overlay",
];

impl Review {
    /// Explain what the combination of message and network access allows.
    pub fn message_risk(&self) -> Option<&'static str> {
        if !reads_messages(&self.capabilities) {
            return None;
        }
        match self.network.len() {
            0 => None,
            1 => Some("This plugin could send your messages to the site listed below."),
            _ => Some("This plugin could send your messages to the sites listed below."),
        }
    }

    /// Whether it asks for anything risky: a powerful permission, a host to
    /// connect to, or any capability that reads, sends, shares or saves what
    /// is yours (every one that isn't in [`HARMLESS`]).
    pub fn risky(&self) -> bool {
        !self.powerful.is_empty()
            || !self.network.is_empty()
            || self.blocks
            || self
                .capabilities
                .iter()
                .any(|capability| !HARMLESS.contains(&capability.as_str()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    pub name: String,
    /// The versions it accepts, as `^1.2`.
    pub version: String,
    pub installed: bool,
}

/// What Options says of the helper that runs plugins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advanced {
    /// The sum of live instances' caps above which the least recently used
    /// idle one is evicted, in MiB.
    pub memory_budget: u32,
    /// Minutes without calls before an instance is evicted.
    pub idle_minutes: u32,
    /// The helper reported incomplete OS sandbox restrictions.
    pub sandbox_unavailable: bool,
    /// What the helper reported of its sandbox, written out as lines, for the
    /// Sandbox check. Empty while no helper has started this session.
    pub sandbox_report: String,
    /// The switch that lets any plugin use a powerful capability, off until
    /// the person turns it on.
    pub powerful: bool,
}

impl Default for Advanced {
    /// The pair the helper has always run with, from
    /// [`yapfast_plugin_api::limits::Limits::default`]: one number for the
    /// defaults, so the page and the runtime can't drift apart.
    fn default() -> Self {
        let limits = yapfast_plugin_api::limits::Limits::default();
        Self {
            memory_budget: limits.memory_mib,
            idle_minutes: limits.idle_minutes,
            sandbox_unavailable: false,
            sandbox_report: String::new(),
            powerful: false,
        }
    }
}

/// The budgets and idle times Advanced offers.
///
/// They are [`yapfast_plugin_api::limits`]'s own arrays, re-exported so the
/// page draws the same steps the runtime snaps to.
pub use yapfast_plugin_api::limits::{IDLE_MINUTES, MEMORY_BUDGETS};

/// What the page asks of the runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// The page opened: start sampling the helper's memory, and check for
    /// updates if a day has passed.
    Open,
    /// The page closed: stop sampling, and drop the catalog.
    Close,
    /// Fetch the marketplace's catalog, if its `HEAD` moved.
    LoadCatalog,
    EditHook(super::registry::HookEdit),
    /// Takes effect at once.
    SetEnabled {
        plugin: String,
        enabled: bool,
    },
    /// Starts a plugin again: one suspended for running out of memory, or one
    /// the devtools reload. A development folder's is read from its folder
    /// again; any other is turned off and on, which clears its suspension.
    Restart {
        plugin: String,
    },
    /// Fetch a marketplace entry, and show its review.
    Install {
        plugin: String,
    },
    /// Fetch a marketplace entry, and install it without a dialog: its own
    /// page listed what it can do beside the button. The review still comes
    /// up when what was fetched asks for anything that page didn't say, or
    /// for access marked in red.
    InstallRead {
        plugin: String,
    },
    /// Fetch a git URL, and show its review.
    Find {
        url: String,
    },
    /// Say yes to what the review shows: the row says it is installing, and
    /// [`Request::Write`] stores it, so the page draws that first.
    Confirm,
    /// Stores what was confirmed.
    Write,
    /// Install these marketplace plugins one after another with no review of
    /// their own: the person read all of them in one. Each is fetched, checked
    /// against its listing, and turned on afterwards when `turn_on`.
    InstallMany {
        plugins: Vec<String>,
        turn_on: bool,
    },
    /// Stops what a bulk install has not started, or dismisses its summary.
    EndBulk,
    /// Whether a marketplace plugin that asks for nothing risky installs
    /// without its review (Advanced). Sent when the page opens and when the
    /// switch moves; a review that shows anything risky is never skipped.
    SkipReview(bool),
    /// Whether a plugin installed from the marketplace or a URL turns on once
    /// it is written (Advanced). Sent when the page opens and when the switch
    /// moves; the review still comes first, and an update never turns on.
    TurnOnInstalled(bool),
    /// Update these installed plugins, as Update all does for every one.
    UpdateMany {
        plugins: Vec<String>,
    },
    /// Close the review, or stop a fetch; nothing is kept.
    Cancel,
    Uninstall {
        plugin: String,
        /// Also remove `data/<id>/`, its storage and settings.
        delete_data: bool,
    },
    /// Takes effect at once.
    Revoke {
        plugin: String,
        permission: Permission,
    },
    /// Update to [`Installed::update`]. One that adds capabilities shows its
    /// review first.
    Update {
        plugin: String,
    },
    /// Update every plugin that has an update, one after another, those that
    /// ask for nothing new. One that asks for more shows its review, and the
    /// rest wait for the person to update them from their rows.
    UpdateAll,
    /// Go back to [`Installed::previous`].
    RollBack {
        plugin: String,
    },
    /// Changes one of its settings, which takes effect at once: the
    /// runtime applies it with [`Form::edit`], stores what changed, and
    /// tells the plugin through `settings.on_change`.
    Setting {
        plugin: String,
        edit: Edit,
    },
    /// The person used a widget a widget setting draws: for the plugin,
    /// as `Input::Widget` is for a slot's.
    SettingWidget {
        plugin: String,
        key: String,
        id: String,
        value: String,
    },
    /// Install a `.js` file the person picked, with the manifest beside it
    /// when there is one and a manifest made from its name when there isn't. It
    /// shows up installed and off: enabling it is the person's next choice.
    InstallScript(PathBuf),
    /// Load a plugin from a folder, and reload it when its files change. The
    /// development loop, for writing one; the page offers `InstallScript` instead.
    LoadFolder(PathBuf),
    SetMemoryBudget(u32),
    SetIdleMinutes(u32),
    /// Turns every plugin off and remembers which were on: safe mode's way to
    /// tell whether a problem is a plugin's.
    TurnAllOff,
    /// Restores the set [`Request::TurnAllOff`] remembered: exactly those on,
    /// and the rest off.
    TurnBackOn,
    /// Looks in the folders other clients keep their plugins in, read-only.
    /// Only ever the person's own click.
    LookForClients,
    /// Reads the folder (or file) the person chose, instead of looking.
    ReadClientFolder(PathBuf),
    /// Installs from the marketplace, turns on and sets up the plugins the
    /// person ticked. A plugin asking for a powerful permission is installed
    /// only with `powerful` (the person said they understand).
    Bring {
        items: Vec<BringItem>,
        powerful: bool,
    },
    /// Drops what was read from other clients and the summary: the screen
    /// closed. Nothing of their files is kept.
    ForgetClients,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Permission {
    Capability(String),
    Host(String),
}

/// The plugin runtime, as the page reaches it.
///
/// The runtime implements it. After answering a request it changes the view
/// at once, or later, from its own events; then it calls
/// `plugin_settings::changed` in the Slint adapter, which shows the view
/// again if the page is open.
pub trait Source {
    fn view(&self) -> &View;
    fn request(&mut self, request: Request);
    /// Hands over the view the runtime built, which is how it says what moved
    /// since the last one. The fixture and the page that says plugins can't run
    /// build their own, and ignore this.
    fn set_view(&mut self, _view: View) {}
}

/// The source of a build whose plugin runtime isn't there: the page says so,
/// and asks for nothing.
#[derive(Debug)]
pub struct Unavailable(View);

impl Default for Unavailable {
    fn default() -> Self {
        Self(View {
            helper: Helper::Missing,
            ..View::default()
        })
    }
}

impl Source for Unavailable {
    fn view(&self) -> &View {
        &self.0
    }

    fn request(&mut self, _: Request) {}
}

/// What a plugin can do, in the few kinds a row has an icon for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    Reads,
    Sends,
    Network,
    Sound,
    Camera,
    Files,
    Other,
}

impl Reach {
    /// The kind a capability is, if it is one of these.
    fn of(capability: &str) -> Reach {
        match capability {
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
            "audio.play" | "audio.speak" | "microphone" | "voice.read" | "voice.control"
            | "sounds.replace" | "voice.soundboard" => Reach::Sound,
            "files.save" | "files.open" | "fs.folder" | "fs.full" => Reach::Files,
            other if other.starts_with("network.local:") => Reach::Network,
            _ => Reach::Other,
        }
    }
}

fn named_capability(name: &str) -> Option<Capability> {
    use serde::Deserialize;
    Capability::deserialize(serde::de::value::StrDeserializer::<serde::de::value::Error>::new(name))
        .ok()
}

fn powerful(capabilities: &[String]) -> impl Iterator<Item = Capability> {
    capabilities
        .iter()
        .filter_map(|name| named_capability(name))
        .filter(|cap| cap.is_powerful())
}

/// The one thing about a plugin's access that its card in the marketplace
/// says: what it can do without the person, or could learn or record. `None`
/// for access that needs no warning; the plugin's page lists all of it.
pub fn caution(capabilities: &[String], hosts: &[String]) -> Option<(&'static str, Tone)> {
    let has = |name: &str| capabilities.iter().any(|each| each == name);
    let red = [
        ("messages.send.background", "Sends messages by itself"),
        ("messages.send.agent", "Sends messages by itself"),
        ("fs.full", "Reads files on this computer"),
        ("fs.folder", "Reads files on this computer"),
        ("net.any", "Can reach any website"),
        ("net.socket", "Can reach any server"),
        ("net.listen", "Lets other apps connect to it"),
        ("microphone", "Can record your microphone"),
        ("voice.camera", "Can turn on your camera"),
        ("voice.screen", "Can share your screen"),
        ("keys.read", "Sees the keys you press"),
        ("voice.soundboard", "Plays soundboard sounds as you"),
    ];
    if let Some((_, words)) = red.into_iter().find(|(name, _)| has(name)) {
        return Some((words, Tone::Danger));
    }
    if danger(capabilities) {
        return Some(("Asks for risky access", Tone::Danger));
    }
    (has("messages.read") && !hosts.is_empty())
        .then_some(("Reads messages and goes online", Tone::Warning))
}

/// Whether any of it is access the page marks in red, which always has a
/// review of its own.
pub fn danger(capabilities: &[String]) -> bool {
    capabilities
        .iter()
        .any(|name| capability(name).1 == Tone::Danger)
}

/// First-use questions like profile changes do not require the powerful tier.
pub fn has_powerful(capabilities: &[String]) -> bool {
    powerful(capabilities).next().is_some()
}

/// A listing has only capability names. The full manifest review can also
/// describe file scope, write access and message limits.
pub fn powerful_lines(capabilities: &[String]) -> Vec<String> {
    powerful(capabilities)
        .map(|cap| cap.summary().to_owned())
        .collect()
}

pub struct PermissionGroup {
    pub reach: Reach,
    pub lines: Vec<(String, Tone)>,
}

impl PermissionGroup {
    pub fn danger(&self) -> bool {
        self.lines.iter().any(|(_, tone)| *tone == Tone::Danger)
    }
}

/// Keep each sentence and its warning level together across the listing and review.
pub fn permission_groups(capabilities: &[String], hosts: &[String]) -> Vec<PermissionGroup> {
    let mut groups: Vec<PermissionGroup> = Vec::new();
    let mut add = |reach, line| {
        let index = groups
            .binary_search_by_key(&reach, |group| group.reach)
            .unwrap_or_else(|index| {
                groups.insert(
                    index,
                    PermissionGroup {
                        reach,
                        lines: Vec::new(),
                    },
                );
                index
            });
        let lines = &mut groups[index].lines;
        if !lines.contains(&line) {
            lines.push(line);
        }
    };
    // Name the destinations before describing general network access.
    for host in hosts {
        add(
            Reach::Network,
            (format!("Connects to {host}"), Tone::Strong),
        );
    }
    for name in capabilities {
        add(Reach::of(name), beside_hosts(name, !hosts.is_empty()));
    }
    groups
}

/// A capability's line in a list that names the hosts apart. Each declared
/// site already has a line. Discord can only preview links to those sites.
/// Other connections require a separate prompt.
fn beside_hosts(name: &str, hosts: bool) -> (String, Tone) {
    match (name, hosts) {
        ("network", false) => ("Can ask to connect to websites".into(), Tone::Normal),
        ("network", true) => (
            "Can request link previews using your Discord account".into(),
            Tone::Normal,
        ),
        _ => capability(name),
    }
}

/// How a line of what a plugin can do is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    /// Bold: it reaches something people care about.
    Strong,
    Muted,
    Success,
    Warning,
    Danger,
}

/// A line of what a plugin can do, in plain words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub tone: Tone,
    /// What revoking it takes away; `None` for a line that only explains.
    pub permission: Option<Permission>,
}

/// The sentence `messages.send.background` must show, in the danger tone,
/// at install and whenever an update adds it.
pub const BACKGROUND_SEND: &str = Capability::MessagesSendBackground.summary();

/// The page emphasizes sensitive grants and marks powerful permissions in red.
pub fn capability(name: &str) -> (String, Tone) {
    describe(name, named_capability(name))
}

fn describe(name: &str, cap: Option<Capability>) -> (String, Tone) {
    if let Some(port) = name.strip_prefix("network.local:") {
        return (
            format!("Connects to an app on this computer on port {port}"),
            Tone::Normal,
        );
    }
    let Some(cap) = cap else {
        return (format!("Uses {name}"), Tone::Normal);
    };
    (cap.summary().into(), permission_tone(cap))
}

fn permission_tone(cap: Capability) -> Tone {
    use Capability::*;
    match cap {
        MessagesSendBackground
        | Microphone
        | VoiceCamera
        | VoiceScreen
        | VoiceSoundboard
        | KeysRead => Tone::Danger,
        _ if cap.is_powerful() => Tone::Danger,
        MessagesRead | MessagesIntercept | MessagesSend | MessagesRetain | ServersManage
        | UploadsIntercept | PrivacyOverride | UiModify | MessagesAttach | ProfileWrite
        | MessagesSearch | DraftsRead | AccountSessions | LinksOffer | SwitcherRank
        | OAuthLogin | UiLock | ServersArrange => Tone::Strong,
        _ => Tone::Normal,
    }
}

/// The review's line for a plugin whose manifest says `on_failure: "block"`.
pub const HOLDS_MESSAGES: &str =
    "If this plugin fails or takes too long to check a message, Yapfast won't send it.";

/// Capabilities, destinations and the warning for message access with network access.
pub fn permission_lines(capabilities: &[String], hosts: &[String]) -> Vec<Line> {
    let mut lines = capability_lines(capabilities);
    lines.extend(hosts.iter().map(|host| Line {
        text: format!("Connects to {host}"),
        tone: Tone::Normal,
        permission: Some(Permission::Host(host.clone())),
    }));
    lines.extend(risk(capabilities, hosts.iter().map(String::as_str)));
    lines
}

impl Installed {
    /// What Copy puts on the clipboard: who the plugin is, what it is doing and
    /// why, where it came from, what it may reach, and every line it logged —
    /// more than the page's "recent log", which is only this session's ring and
    /// only what was on screen. It is written to be pasted into a bug report.
    pub fn report(&self) -> String {
        let mut out = String::new();
        let _ = write!(out, "{} {}", self.name, self.version);
        if !self.name.is_empty() && !self.version.is_empty() {
            out.push_str(" — ");
        }
        let _ = writeln!(out, "{}", self.id);
        let _ = writeln!(out, "Status: {}", self.status.text());
        let _ = writeln!(out, "Enabled: {}", if self.enabled { "yes" } else { "no" });
        let _ = writeln!(
            out,
            "Origin: {} {}{}{}",
            match self.origin {
                Origin::Marketplace => "marketplace",
                Origin::Url => "git URL",
                Origin::Folder => "folder",
            },
            self.source,
            if self.path.is_empty() {
                String::new()
            } else {
                format!("#path={}", self.path)
            },
            self.commit
                .is_empty()
                .then(String::new)
                .unwrap_or_else(|| format!(" @ {}", short_commit(&self.commit))),
        );
        if !self.license.is_empty() {
            let _ = writeln!(out, "License: {}", self.license);
        }
        let _ = writeln!(out, "{}", memory(self.memory_pages).0);
        if self.capabilities.is_empty() {
            out.push_str("Capabilities: none\n");
        } else {
            let _ = writeln!(out, "Capabilities: {}", self.capabilities.join(", "));
        }
        for grant in &self.grants {
            let _ = writeln!(
                out,
                "Host: {} ({}{}{})",
                grant.host,
                if grant.declared {
                    "declared"
                } else {
                    "not declared"
                },
                if grant.allowed {
                    ", allowed"
                } else {
                    ", denied"
                },
                if grant.remembered {
                    ", remembered"
                } else {
                    ", this session"
                },
            );
        }
        if self.quiet_denials > 0 {
            let _ = writeln!(out, "Denied without asking: {}", self.quiet_denials);
        }
        out.push_str("Log:\n");
        if self.log.is_empty() {
            out.push_str("  (nothing this session)\n");
        }
        for line in &self.log {
            let _ = writeln!(out, "  {} {}", line.at, line.text);
        }
        out
    }

    /// What it can do in the kinds the review has, for its page: the hosts it
    /// declared and those answered in the popup first, each line with what
    /// revoking it takes away.
    pub fn access(&self) -> Vec<(Reach, Vec<Line>)> {
        let mut kinds: std::collections::BTreeMap<Reach, Vec<Line>> = Default::default();
        if !self.grants.is_empty() {
            kinds.insert(Reach::Network, grant_lines(&self.grants));
        }
        for name in &self.capabilities {
            let (text, tone) = beside_hosts(name, !self.grants.is_empty());
            let lines = kinds.entry(Reach::of(name)).or_default();
            if lines.iter().any(|line| line.text == text) {
                continue;
            }
            let asked = named_capability(name).is_some_and(Capability::asks_first);
            lines.push(Line {
                text,
                tone,
                permission: asked.then(|| Permission::Capability(name.clone())),
            });
        }
        kinds.into_iter().collect()
    }

    /// Where it could send the messages it reads, if anywhere.
    pub fn message_risk(&self) -> Option<Line> {
        let allowed = self.grants.iter().filter(|grant| grant.allowed);
        risk(&self.capabilities, allowed.map(|grant| grant.host.as_str()))
    }
}

/// A line per capability.
///
/// Only a capability the person answered for has something to take back:
/// the powerful tier and `profile.write`, whose next use asks again. The
/// rest are the manifest's own, which only an uninstall takes away, so their
/// lines carry no Revoke.
fn capability_lines(capabilities: &[String]) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    for name in capabilities {
        let cap = named_capability(name);
        let (text, tone) = describe(name, cap);
        if lines.iter().any(|line| line.text == text) {
            continue;
        }
        let revocable = cap.is_some_and(Capability::asks_first);
        lines.push(Line {
            text,
            tone,
            permission: revocable.then(|| Permission::Capability(name.clone())),
        });
    }
    lines
}

fn reads_messages(capabilities: &[String]) -> bool {
    capabilities.iter().any(|name| name == "messages.read")
}

/// On the installed page, denied and allowed sites appear together. Name
/// only the sites that can receive messages in the warning.
fn risk<'a>(capabilities: &[String], mut hosts: impl Iterator<Item = &'a str>) -> Option<Line> {
    if !reads_messages(capabilities) {
        return None;
    }
    let first = hosts.next()?;
    let mut text = format!("This plugin could send your messages to {first}");
    let mut rest = hosts.peekable();
    while let Some(host) = rest.next() {
        text.push_str(if rest.peek().is_none() { " and " } else { ", " });
        text.push_str(host);
    }
    text.push('.');
    Some(Line {
        text,
        tone: Tone::Warning,
        permission: None,
    })
}

/// What a plugin may connect to, and what the user answered, a line each.
fn grant_lines(grants: &[Grant]) -> Vec<Line> {
    grants
        .iter()
        .map(|grant| {
            let text = match (grant.declared, grant.allowed, grant.remembered) {
                (true, _, _) => format!("Connects to {}", grant.host),
                (false, true, true) => format!("Connects to {}, as you allowed", grant.host),
                (false, true, false) => {
                    format!("Connects to {}, as you allowed this session", grant.host)
                }
                (false, false, true) => format!("Never asks again for {}", grant.host),
                (false, false, false) => format!("Denied {} this session", grant.host),
            };
            Line {
                text,
                tone: if grant.allowed {
                    Tone::Normal
                } else {
                    Tone::Muted
                },
                // A declared host is the manifest's own, which only an
                // uninstall takes away.
                permission: (!grant.declared).then(|| Permission::Host(grant.host.clone())),
            }
        })
        .collect()
}

/// What a plugin reaches, in short, for a marketplace row: the areas of its
/// capabilities and how many hosts, as `messages, 1 host`.
pub fn reach(capabilities: &[String], hosts: &[String]) -> String {
    let mut areas: Vec<&str> = Vec::new();
    for name in capabilities {
        let area = name.split(['.', ':']).next().unwrap_or(name);
        if !areas.contains(&area) {
            areas.push(area);
        }
    }
    let hosts = match hosts.len() {
        0 => None,
        1 => Some("1 host".to_owned()),
        count => Some(format!("{count} hosts")),
    };
    let mut parts: Vec<String> = areas.into_iter().map(str::to_owned).collect();
    parts.extend(hosts);
    if parts.is_empty() {
        "no permissions".into()
    } else {
        parts.join(", ")
    }
}

/// A memory cap in words, and whether it asks for more than the default.
pub fn memory(pages: u32) -> (String, Tone) {
    let mib = pages.div_ceil(16);
    if pages > DEFAULT_PAGES {
        (
            format!(
                "{mib} MiB memory limit, above the usual {} MiB",
                DEFAULT_PAGES / 16
            ),
            Tone::Warning,
        )
    } else {
        (format!("{mib} MiB memory limit"), Tone::Normal)
    }
}

/// An amount of memory in bytes, as `5.4 MiB`.
pub fn bytes(amount: u64) -> String {
    const MIB: f64 = 1024.0 * 1024.0;
    format!("{:.1} MiB", amount as f64 / MIB)
}

/// The first eight characters of a commit, as the page shows it.
pub fn short_commit(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}

/// The page's sample plugins, for `--preview` and tests. It answers
/// requests at once, as a runtime would once its work is done, so each part
/// of the page can be tried. URLs ending in `/no-manifest`, `/lfs`, `/huge`
/// or `/slow`, and any that isn't `https://`, fail as a fetch would.
#[derive(Debug)]
pub struct Fixture {
    view: View,
    /// The marketplace's listings, held while the catalog is unloaded.
    listings: Vec<Listing>,
}

impl Default for Fixture {
    fn default() -> Self {
        Self::new()
    }
}

impl Fixture {
    pub fn new() -> Self {
        let rev = |seed: &str| format!("{seed:0<40}");
        let strings = |items: &[&str]| items.iter().map(|&item| item.to_owned()).collect();
        let installed = vec![
            Installed {
                id: "com.example.word-filter".into(),
                name: "Word Filter".into(),
                description: "Hides words you'd rather not read.".into(),
                authors: strings(&["Ada"]),
                version: "1.4.0".into(),
                enabled: true,
                status: Status::Running,
                update: Some(Update {
                    version: "1.5.0".into(),
                    changes: "Hides whole phrases, and no longer misses words in bold.".into(),
                    adds: Vec::new(),
                }),
                previous: Some("1.3.2".into()),
                origin: Origin::Marketplace,
                source: "https://codeberg.org/ada/word-filter".into(),
                path: String::new(),
                commit: "051b765bb6abe4fe95d5e4f489f03ad7b137edbc".into(),
                license: "MIT".into(),
                capabilities: strings(&["messages.read", "messages.intercept", "storage"]),
                grants: vec![
                    Grant {
                        host: "api.example.com".into(),
                        declared: true,
                        allowed: true,
                        remembered: true,
                    },
                    Grant {
                        host: "cdn.example.net".into(),
                        declared: false,
                        allowed: true,
                        remembered: true,
                    },
                ],
                memory_pages: 128,
                quiet_denials: 0,
                settings: Fixture::word_filter_settings(),
                log: vec![
                    LogLine {
                        at: "14:02:11".into(),
                        text: "Loaded 42 words".into(),
                        error: false,
                    },
                    LogLine {
                        at: "14:07:40".into(),
                        text: "Hid 3 words in #general".into(),
                        error: false,
                    },
                ],
                usage: Usage {
                    recent_cpu: std::time::Duration::from_millis(38),
                    recent_calls: 61,
                    cpu: std::time::Duration::from_millis(4_210),
                    calls: 9_812,
                    memory: Some(3_407_872),
                    peak_memory: Some(4_194_304),
                },
                ..Installed::default()
            },
            Installed {
                id: "org.example.translate".into(),
                name: "Translate".into(),
                description: "Translates messages into your language.".into(),
                authors: strings(&["Bea", "Cy"]),
                version: "0.9.1".into(),
                enabled: true,
                status: Status::Suspended(Suspension::OutOfMemory),
                origin: Origin::Url,
                source: "https://github.com/bea/translate".into(),
                path: "plugins/translate".into(),
                commit: rev("9f2c1d"),
                license: "GPL-3.0-or-later".into(),
                capabilities: strings(&["messages.read"]),
                grants: vec![Grant {
                    host: "translate.example.org".into(),
                    declared: true,
                    allowed: true,
                    remembered: true,
                }],
                memory_pages: DEFAULT_PAGES,
                quiet_denials: 4,
                log: vec![LogLine {
                    at: "13:58:02".into(),
                    text: "Translate ran out of its 16 MiB and was restarted.".into(),
                    error: true,
                }],
                usage: Usage {
                    recent_cpu: std::time::Duration::from_millis(1_640),
                    recent_calls: 212,
                    cpu: std::time::Duration::from_millis(31_900),
                    calls: 18_400,
                    memory: Some(0),
                    peak_memory: Some(16_777_216),
                },
                ..Installed::default()
            },
            Installed {
                id: "net.example.quiet-hours".into(),
                name: "Quiet Hours".into(),
                description: "Mutes servers at night.".into(),
                authors: strings(&["Dee"]),
                version: "2.0.0".into(),
                enabled: false,
                status: Status::Off,
                origin: Origin::Marketplace,
                source: "https://gitlab.com/dee/quiet-hours".into(),
                commit: rev("4be07a"),
                license: "Apache-2.0".into(),
                capabilities: strings(&["notifications.manage", "storage"]),
                memory_pages: 64,
                ..Installed::default()
            },
        ];
        let listing = |id: &str,
                       name: &str,
                       description: &str,
                       author: &str,
                       category: &str,
                       capabilities: &[&str],
                       network: &[&str]| Listing {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            author: author.into(),
            version: "1.0.0".into(),
            category: category.into(),
            tags: Vec::new(),
            icon: None,
            reviewed: true,
            capabilities: strings(capabilities),
            network: strings(network),
            ..Listing::default()
        };
        let mut listings = vec![
            Listing {
                version: "1.4.0".into(),
                ..listing(
                    "com.example.word-filter",
                    "Word Filter",
                    "Hides words you'd rather not read.",
                    "Ada",
                    "Chat",
                    &["messages.read", "messages.intercept", "storage"],
                    &["api.example.com"],
                )
            },
            listing(
                "net.example.quiet-hours",
                "Quiet Hours",
                "Mutes servers at night.",
                "Dee",
                "Notifications",
                &["notifications.manage", "storage"],
                &[],
            ),
            listing(
                "org.example.pronouns",
                "Pronouns",
                "Shows people's pronouns beside their names.",
                "Eli",
                "People",
                &["people.read"],
                &["pronoundb.example.org"],
            ),
            listing(
                "org.example.timestamps",
                "Local Times",
                "Turns times in messages into your time zone.",
                "Fen",
                "Chat",
                &["messages.read"],
                &[],
            ),
            listing(
                "org.example.read-aloud",
                "Read Aloud",
                "Reads new messages in a channel aloud.",
                "Gus",
                "Accessibility",
                &["messages.read", "audio.speak"],
                &[],
            ),
        ];
        // Enough rows to scroll the list, as a real catalog would.
        for index in 1..=40 {
            listings.push(Listing {
                reviewed: index % 3 != 0,
                ..listing(
                    &format!("org.example.sample-{index}"),
                    &format!("Sample {index}"),
                    "A sample plugin, to fill the list.",
                    "Yapfast",
                    ["Chat", "Appearance", "Utilities"][index % 3],
                    &["storage"],
                    &[],
                )
            });
        }
        Self {
            view: View {
                helper: Helper::Running {
                    memory: Some(5_662_310),
                },
                installed,
                ..View::default()
            },
            listings,
        }
    }

    /// Word Filter's settings, which use every type a setting can have.
    fn word_filter_settings() -> Form {
        let manifest = super::Manifest::parse(include_str!(
            "../../../testing/plugins/word-filter/yapfast-plugin.json"
        ))
        .expect("the sample's manifest is valid");
        let schema = Arc::clone(&manifest.settings);
        let mut form = Form::new(Arc::clone(&schema), schema.defaults());
        let tree: super::ui::Tree = serde_json::from_str(
            r#"{ "rows": [{ "framed": true, "cells": [
                { "kind": "muted", "text": "Oh h*ck, I forgot the" },
                { "kind": "badge", "text": "d***", "tone": "warning" }
            ] }] }"#,
        )
        .expect("the sample's tree is valid");
        form.widgets.insert("preview".into(), Arc::new(tree));
        // Shows a refusal as a form does once a field takes a bad value.
        form.edit(Edit::Set {
            key: "shortest".into(),
            value: super::settings::Input::Text("0".into()),
        });
        form
    }

    fn plugin_mut(&mut self, id: &str) -> Option<&mut Installed> {
        self.view
            .installed
            .iter_mut()
            .find(|plugin| plugin.id == id)
    }

    fn review_of(listing: &Listing) -> Review {
        Review {
            id: listing.id.clone(),
            name: listing.name.clone(),
            version: listing.version.clone(),
            authors: if listing.author.is_empty() {
                Vec::new()
            } else {
                vec![listing.author.clone()]
            },
            description: listing.description.clone(),
            changes: String::new(),
            icon: listing.icon.clone(),
            source: format!("https://codeberg.org/{}", listing.author.to_lowercase()),
            path: String::new(),
            commit: format!("{:0<40}", "c0ffee"),
            reviewed: listing.reviewed,
            capabilities: listing.capabilities.clone(),
            network: listing.network.clone(),
            memory_pages: DEFAULT_PAGES,
            dependencies: Vec::new(),
            blocks: false,
            replaces: None,
            assets: None,
            powerful: Vec::new(),
        }
    }

    fn found(url: &str) -> Result<Review, FetchError> {
        let url = url.trim();
        if url.starts_with("git@") || url.starts_with("ssh://") {
            return Err(FetchError::Ssh);
        }
        let Some(rest) = url.strip_prefix("https://") else {
            return Err(FetchError::NotHttps);
        };
        let tail = rest.trim_end_matches('/');
        if tail.ends_with("/no-manifest") {
            return Err(FetchError::NoManifest);
        }
        if tail.ends_with("/lfs") {
            return Err(FetchError::LfsPointer("plugin.js".into()));
        }
        if tail.ends_with("/huge") {
            return Err(FetchError::TooLarge);
        }
        if tail.ends_with("/slow") {
            return Err(FetchError::TimedOut);
        }
        let name = tail.rsplit('/').next().unwrap_or(tail);
        let title: String = name
            .split(['-', '_'])
            .filter(|word| !word.is_empty())
            .map(|word| {
                let mut letters = word.chars();
                letters.next().map_or_else(String::new, |first| {
                    first.to_uppercase().chain(letters).collect()
                })
            })
            .collect::<Vec<_>>()
            .join(" ");
        Ok(Review {
            id: format!("com.example.{}", name.to_lowercase()),
            name: if title.is_empty() {
                "Plugin".into()
            } else {
                title
            },
            version: "0.3.0".into(),
            authors: Vec::new(),
            description: String::new(),
            changes: String::new(),
            icon: None,
            source: url.to_owned(),
            path: url
                .split_once("#path=")
                .map_or_else(String::new, |(_, path)| path.to_owned()),
            commit: "7d1e4a90c3b2f5e6a7d8c9b0a1f2e3d4c5b6a7f8".into(),
            reviewed: false,
            capabilities: vec![
                "messages.read".into(),
                "messages.send.background".into(),
                "storage".into(),
            ],
            network: vec!["hooks.example.com".into()],
            memory_pages: 512,
            dependencies: vec![Dependency {
                name: "Word Filter".into(),
                version: "^1.4".into(),
                installed: true,
            }],
            blocks: false,
            replaces: None,
            assets: None,
            powerful: Vec::new(),
        })
    }
}

impl Source for Fixture {
    fn view(&self) -> &View {
        &self.view
    }

    fn request(&mut self, request: Request) {
        match request {
            Request::Open => {}
            Request::Close => self.view.catalog = Catalog::Unloaded,
            Request::LoadCatalog => {
                self.view.catalog = Catalog::Ready(Arc::from(self.listings.clone()));
            }
            Request::SetEnabled { plugin, enabled } => {
                if let Some(plugin) = self.plugin_mut(&plugin) {
                    plugin.enabled = enabled;
                    plugin.status = if enabled { Status::Idle } else { Status::Off };
                }
            }
            Request::Restart { plugin } => {
                if let Some(plugin) = self.plugin_mut(&plugin) {
                    plugin.enabled = true;
                    plugin.status = Status::Idle;
                }
            }
            Request::Install { plugin } | Request::InstallRead { plugin } => {
                if let Some(listing) = self.listings.iter().find(|listing| listing.id == plugin) {
                    self.view.find = Find::Review(Box::new(Self::review_of(listing)));
                }
            }
            Request::Find { url } => {
                self.view.find = match Self::found(&url) {
                    Ok(review) => Find::Review(Box::new(review)),
                    Err(error) => Find::Failed { url, error },
                };
            }
            Request::Confirm => {
                let Find::Review(review) = std::mem::take(&mut self.view.find) else {
                    return;
                };
                self.view.installed.retain(|plugin| plugin.id != review.id);
                self.view.installed.push(Installed {
                    id: review.id,
                    name: review.name,
                    version: review.version,
                    // The sample has no bytes for it; the page draws the initial.
                    icon: None,
                    enabled: true,
                    status: Status::Idle,
                    origin: if review.reviewed {
                        Origin::Marketplace
                    } else {
                        Origin::Url
                    },
                    source: review.source,
                    path: review.path,
                    commit: review.commit,
                    license: "MIT".into(),
                    grants: review
                        .network
                        .into_iter()
                        .map(|host| Grant {
                            host,
                            declared: true,
                            allowed: true,
                            remembered: true,
                        })
                        .collect(),
                    capabilities: review.capabilities,
                    memory_pages: review.memory_pages,
                    ..Installed::default()
                });
            }
            Request::Cancel => self.view.find = Find::Idle,
            Request::Write
            | Request::EndBulk
            | Request::SkipReview(_)
            | Request::TurnOnInstalled(_) => {}
            Request::InstallMany { plugins, turn_on } => {
                for id in plugins {
                    let Some(listing) = self.listings.iter().find(|listing| listing.id == id)
                    else {
                        continue;
                    };
                    let review = Self::review_of(listing);
                    self.view.installed.retain(|plugin| plugin.id != review.id);
                    self.view.installed.push(Installed {
                        id: review.id,
                        name: review.name,
                        version: review.version,
                        enabled: turn_on,
                        status: if turn_on { Status::Idle } else { Status::Off },
                        origin: Origin::Marketplace,
                        capabilities: review.capabilities,
                        memory_pages: review.memory_pages,
                        ..Installed::default()
                    });
                }
            }
            Request::UpdateMany { plugins } => {
                for plugin in &mut self.view.installed {
                    if plugins.contains(&plugin.id)
                        && let Some(update) = plugin.update.take_if(|update| update.adds.is_empty())
                    {
                        plugin.previous =
                            Some(std::mem::replace(&mut plugin.version, update.version));
                    }
                }
            }
            Request::Uninstall { plugin, .. } => {
                self.view
                    .installed
                    .retain(|installed| installed.id != plugin);
            }
            Request::Revoke { plugin, permission } => {
                if let Some(plugin) = self.plugin_mut(&plugin) {
                    match permission {
                        Permission::Capability(name) => {
                            plugin.capabilities.retain(|held| *held != name);
                        }
                        Permission::Host(host) => plugin.grants.retain(|grant| grant.host != host),
                    }
                }
            }
            Request::Update { plugin } => {
                if let Some(plugin) = self.plugin_mut(&plugin)
                    && let Some(update) = plugin.update.take()
                {
                    plugin.previous = Some(std::mem::replace(&mut plugin.version, update.version));
                    plugin.capabilities.extend(update.adds);
                }
            }
            Request::UpdateAll => {
                for plugin in &mut self.view.installed {
                    if let Some(update) = plugin.update.take_if(|update| update.adds.is_empty()) {
                        plugin.previous =
                            Some(std::mem::replace(&mut plugin.version, update.version));
                    }
                }
            }
            Request::RollBack { plugin } => {
                if let Some(plugin) = self.plugin_mut(&plugin)
                    && let Some(previous) = plugin.previous.take()
                {
                    let newer = std::mem::replace(&mut plugin.version, previous);
                    plugin.update = Some(Update {
                        version: newer,
                        changes: String::new(),
                        adds: Vec::new(),
                    });
                }
            }
            Request::Setting { plugin, edit } => {
                if let Some(plugin) = self.plugin_mut(&plugin) {
                    plugin.settings.edit(edit);
                }
            }
            Request::SettingWidget { .. } => {}
            // The fixture has no store to install into: what a picked file
            // becomes is the runtime's to say.
            Request::InstallScript(_) => {}
            Request::LoadFolder(folder) => {
                let name = folder
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Folder plugin".into());
                self.view.installed.push(Installed {
                    id: format!("dev.local.{}", name.to_lowercase()),
                    name,
                    version: "0.0.0".into(),
                    enabled: true,
                    status: Status::Idle,
                    origin: Origin::Folder,
                    source: folder.display().to_string(),
                    memory_pages: DEFAULT_PAGES,
                    ..Installed::default()
                });
            }
            Request::EditHook(_) => {} // Preview has no running hooks.
            Request::SetMemoryBudget(mib) => self.view.advanced.memory_budget = mib,
            Request::SetIdleMinutes(minutes) => self.view.advanced.idle_minutes = minutes,
            Request::TurnAllOff => {
                for plugin in &mut self.view.installed {
                    if plugin.enabled {
                        self.view.all_off.push(plugin.id.clone());
                        plugin.enabled = false;
                        plugin.status = Status::Off;
                    }
                }
            }
            Request::TurnBackOn => {
                let wanted = std::mem::take(&mut self.view.all_off);
                for plugin in &mut self.view.installed {
                    plugin.enabled = wanted.contains(&plugin.id);
                    plugin.status = if plugin.enabled {
                        Status::Idle
                    } else {
                        Status::Off
                    };
                }
            }
            // The sample looks nowhere on its own either: only a folder it is
            // handed is read.
            Request::LookForClients => {
                self.view.bring.found = Some(Arc::from(Vec::new()));
            }
            Request::ReadClientFolder(path) => match crate::bring::read_chosen(&path) {
                Ok(found) => self.view.bring.found = Some(Arc::from(vec![found])),
                Err(problem) => self.view.bring.problem = Some(problem),
            },
            Request::Bring { items, .. } => {
                let done: Vec<Brought> = items
                    .into_iter()
                    .map(|item| Brought {
                        applied: item.settings.keys().cloned().collect(),
                        id: item.id,
                        name: item.name,
                        theirs: item.theirs,
                        result: Ok(()),
                        already: false,
                        refused: Vec::new(),
                        unknown: item.unknown,
                    })
                    .collect();
                self.view.bring.run = BringRun::Done(Arc::from(done));
            }
            Request::ForgetClients => self.view.bring = BringView::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listing_and_import_warnings_cover_every_powerful_capability() {
        for cap in Capability::ALL {
            let names = [cap.as_str().to_owned()];
            assert_eq!(has_powerful(&names), cap.is_powerful(), "{cap}");
            assert_eq!(
                !powerful_lines(&names).is_empty(),
                cap.is_powerful(),
                "{cap}"
            );
        }
    }

    /// The camera and the screen are a kind of their own, in the danger tone
    /// line by line; `network` is the network's.
    #[test]
    fn the_camera_and_the_screen_are_a_red_kind_of_their_own() {
        let caps = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        let kinds = permission_groups(
            &caps(&["voice.control", "voice.camera", "voice.screen", "network"]),
            &[],
        );
        let said: Vec<Reach> = kinds.iter().map(|kind| kind.reach).collect();
        assert_eq!(said, [Reach::Network, Reach::Sound, Reach::Camera]);
        let camera = &kinds[2];
        assert!(camera.danger());
        assert!(camera.lines.iter().all(|(_, tone)| *tone == Tone::Danger));
        assert_eq!(camera.lines.len(), 2);
        assert!(
            !kinds[1].danger(),
            "the microphone and speakers' line isn't"
        );
    }

    /// A row's icons are the kinds of what a plugin can do, each with the
    /// review's own sentences, and a plugin with a powerful permission has a
    /// chip that says so.
    #[test]
    fn a_plugins_permissions_fall_in_a_few_kinds_with_the_reviews_words() {
        let caps = |names: &[&str]| -> Vec<String> {
            names.iter().map(|name| (*name).to_owned()).collect()
        };
        assert_eq!(
            permission_groups(&caps(&["storage", "servers.read"]), &[])[0].reach,
            Reach::Other
        );
        let kinds = permission_groups(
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
        assert_eq!(
            kinds[0].lines,
            [("Reads your messages".to_owned(), Tone::Strong)]
        );
        assert_eq!(
            kinds[2].lines,
            [
                ("Connects to api.example.com".to_owned(), Tone::Strong),
                ("Can send your data to any website".to_owned(), Tone::Danger)
            ]
        );
        assert!(
            kinds[2].danger() && !kinds[0].danger(),
            "net.any is in the danger tone"
        );
        // Only the powerful tier gets the chip, and with the review's sentence.
        assert!(powerful_lines(&caps(&["messages.read", "profile.write"])).is_empty());
        assert_eq!(
            powerful_lines(&caps(&["messages.read", "fs.full"])),
            ["Reads every file in your home folder or disk"]
        );
    }

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|line| line.text.as_str()).collect()
    }

    #[test]
    fn every_capability_has_words_of_its_own_in_the_review() {
        for each in Capability::ALL {
            let (text, _) = capability(each.as_str());
            assert!(
                !text.starts_with("Uses "),
                "{each} has no sentence of its own: {text}"
            );
        }
        assert_eq!(
            capability("net.socket").1,
            Tone::Danger,
            "the powerful tier in red"
        );
        assert_eq!(
            capability("links.offer").1,
            Tone::Strong,
            "what you click reaches it"
        );
        let (line, tone) = capability("voice.soundboard");
        assert_eq!(tone, Tone::Danger);
        assert!(line.contains("everyone in the call"), "{line}");
        assert!(capability("sounds.replace").0.contains("volume"));
    }

    #[test]
    fn a_listing_is_found_by_the_name_another_client_has_it_under() {
        let listing = Listing {
            name: "Call Length".into(),
            category: "Voice".into(),
            ported_from: vec![crate::bring::Original {
                family: None,
                name: "CallTimer".into(),
            }],
            ..Listing::default()
        };
        for found in ["", "calltimer", "call timer", "Call-Length", "voice"] {
            assert!(listing.matches(found), "{found}");
        }
        assert!(listing.named("call t") && !listing.named("voice"));
        assert!(!listing.named("") && !listing.matches("timers"));
    }

    #[test]
    fn a_card_warns_of_the_riskiest_access_and_of_nothing_ordinary() {
        let strings =
            |names: &[&str]| -> Vec<String> { names.iter().map(|&name| name.to_owned()).collect() };
        let said = |capabilities: &[&str], hosts: &[&str]| {
            caution(&strings(capabilities), &strings(hosts))
        };
        assert_eq!(said(&["storage", "messages.read"], &[]), None);
        assert_eq!(said(&["network"], &["example.com"]), None);
        assert_eq!(
            said(&["messages.read", "network"], &["example.com"]),
            Some(("Reads messages and goes online", Tone::Warning))
        );
        assert_eq!(
            said(&["messages.read", "net.any"], &["example.com"]),
            Some(("Can reach any website", Tone::Danger))
        );
        // Every permission marked in red has a warning on its card.
        for cap in Capability::ALL {
            let name = cap.as_str();
            if capability(name).1 == Tone::Danger {
                let (words, tone) = said(&[name], &[]).expect(name);
                assert_eq!(tone, Tone::Danger, "{name}");
                assert_ne!(words, "Asks for risky access", "{name} has its own words");
            }
        }
    }

    #[test]
    fn a_plugins_source_opens_at_the_commit_it_is_pinned_to() {
        let page = |repo| code_page(repo, "packages/a", "abc");
        assert_eq!(
            page("https://github.com/yapfast/plugins"),
            "https://github.com/yapfast/plugins/tree/abc/packages/a"
        );
        assert_eq!(
            page("https://codeberg.org/ada/filter.git"),
            "https://codeberg.org/ada/filter/src/commit/abc/packages/a"
        );
        assert_eq!(
            page("https://git.example.org/a"),
            "https://git.example.org/a"
        );
        assert_eq!(page("file:///home/ada/a"), "");
    }

    #[test]
    fn a_review_that_asks_for_nothing_risky_says_so() {
        let review = |capabilities: &[&str], network: &[&str]| Review {
            capabilities: capabilities.iter().map(ToString::to_string).collect(),
            network: network.iter().map(ToString::to_string).collect(),
            ..Review::default()
        };
        assert!(!review(&[], &[]).risky());
        assert!(!review(&["storage", "ui.modify", "audio.play"], &[]).risky());
        assert!(review(&["messages.read"], &[]).risky(), "it reads");
        assert!(review(&["storage"], &["api.example.com"]).risky(), "a host");
        assert!(review(&["files.save"], &[]).risky(), "your files");
        assert!(
            review(&["somethingnew"], &[]).risky(),
            "what isn't known harmless is not"
        );
        let mut powerful = review(&["storage"], &[]);
        powerful.powerful.push("Reads any folder".into());
        assert!(powerful.risky());
    }

    #[test]
    fn a_selections_run_is_over_when_every_row_has_its_answer() {
        let row = |state| BulkRow {
            id: "a".into(),
            name: "A".into(),
            state,
        };
        let bulk = Bulk {
            rows: vec![
                row(BulkState::Installed),
                row(BulkState::Skipped("already installed".into())),
                row(BulkState::Failed("why".into())),
            ],
            turn_on: true,
        };
        assert!(bulk.finished());
        assert_eq!(bulk.counts(), (1, 1, 1));
        let running = Bulk {
            rows: vec![row(BulkState::Installed), row(BulkState::Fetching)],
            turn_on: false,
        };
        assert!(!running.finished());
    }

    #[test]
    fn capabilities_read_in_plain_words_with_the_risky_combination_called_out() {
        let lines = permission_lines(
            &["messages.read".into(), "storage".into()],
            &["api.example.com".into(), "*.cdn.example.com".into()],
        );
        assert_eq!(
            texts(&lines),
            [
                "Reads your messages",
                "Keeps its own data",
                "Connects to api.example.com",
                "Connects to *.cdn.example.com",
                "This plugin could send your messages to api.example.com and *.cdn.example.com.",
            ]
        );
        assert_eq!(lines[0].tone, Tone::Strong);
        assert_eq!(lines[4].tone, Tone::Warning);
        assert_eq!(lines[4].permission, None);
        assert_eq!(
            lines[0].permission, None,
            "a manifest's own capability has nothing to take back"
        );
        let asked = permission_lines(&["profile.write".into(), "fs.folder".into()], &[]);
        assert!(
            asked.iter().all(|line| line.permission.is_some()),
            "an answered one has Revoke"
        );
        // Without a host, reading messages is one line, and nothing more.
        assert_eq!(
            texts(&permission_lines(&["messages.read".into()], &[])),
            ["Reads your messages"]
        );
    }

    /// What Copy puts on the clipboard says more than the pane: who the plugin
    /// is, why it is where it is, and every line it logged, in one block.
    #[test]
    fn a_plugins_report_is_what_a_person_pastes_when_asking_why() {
        let plugin = Installed {
            id: "local.ping".into(),
            name: "Ping".into(),
            version: "0.1.0".into(),
            enabled: true,
            status: Status::Suspended(Suspension::Failed(
                "the helper didn't answer its load request within 10 s".into(),
            )),
            origin: Origin::Folder,
            source: "file:///home/someone/plugins".into(),
            commit: "0123456789abcdef".into(),
            capabilities: vec!["messages.read".into()],
            grants: vec![Grant {
                host: "api.example.com".into(),
                declared: true,
                allowed: true,
                remembered: true,
            }],
            memory_pages: 64,
            log: vec![LogLine {
                at: "19:03:43".into(),
                text: "yapfast: the helper didn't answer its load request within 10 s".into(),
                error: true,
            }],
            ..Installed::default()
        };
        let report = plugin.report();
        for wanted in [
            "Ping",
            "local.ping",
            "Suspended: the helper didn't answer its load request within 10 s",
            "Enabled: yes",
            "folder",
            "file:///home/someone/plugins",
            "01234567",
            "4 MiB memory limit",
            "messages.read",
            "api.example.com",
            "19:03:43",
        ] {
            assert!(report.contains(wanted), "{wanted} is in:\n{report}");
        }
        // A plugin that logged nothing says so rather than leaving the section
        // out, so the report's shape doesn't depend on what happened.
        let quiet = Installed::default().report();
        assert!(quiet.contains("Log:\n  (nothing this session)"), "{quiet}");
    }

    #[test]
    fn a_plugins_page_words_its_grants_and_warns_only_of_hosts_it_may_reach() {
        let plugin = Installed {
            capabilities: vec!["messages.read".into()],
            grants: vec![
                Grant {
                    host: "api.example.com".into(),
                    declared: true,
                    allowed: true,
                    remembered: true,
                },
                Grant {
                    host: "tracker.example.net".into(),
                    declared: false,
                    allowed: false,
                    remembered: true,
                },
            ],
            ..Installed::default()
        };
        let access = plugin.access();
        assert_eq!(access[0].0, Reach::Reads);
        assert_eq!(texts(&access[0].1), ["Reads your messages"]);
        assert_eq!(access[1].0, Reach::Network);
        assert_eq!(
            texts(&access[1].1),
            [
                "Connects to api.example.com",
                "Never asks again for tracker.example.net",
            ]
        );
        assert_eq!(
            plugin.message_risk().expect("a warning").text,
            "This plugin could send your messages to api.example.com."
        );
    }

    /// A script's error comes with the calls that led to it, which only the
    /// log has room for.
    #[test]
    fn what_went_wrong_is_one_line() {
        let why = "Error: no audio device\n    at start (plugin.js:2:11)\n";
        assert_eq!(
            Status::Faulted(why.into()).trouble().as_deref(),
            Some("Didn't work the last time: no audio device")
        );
        assert_eq!(
            Status::Suspended(Suspension::Failed(why.into()))
                .trouble()
                .as_deref(),
            Some("Stopped: no audio device")
        );
        assert_eq!(Status::Running.trouble(), None);
    }

    #[test]
    fn background_sending_says_it_can_get_an_account_banned_in_the_danger_tone() {
        let (text, tone) = capability("messages.send.background");
        assert_eq!(text, BACKGROUND_SEND);
        assert!(text.contains("can get your Discord account banned"));
        assert_eq!(tone, Tone::Danger);
    }

    #[test]
    fn hearing_every_key_is_said_in_the_danger_tone_and_is_risky() {
        let (text, tone) = capability("keys.read");
        assert_eq!(
            text,
            "Sees which keys you press anywhere in Yapfast (not what you type into other apps)"
        );
        assert_eq!(tone, Tone::Danger);
        let review = Review {
            capabilities: vec!["keys.read".into(), "audio.play".into()],
            ..Review::default()
        };
        assert!(review.risky(), "what you type could be spelled out from it");
    }

    #[test]
    fn the_review_only_lists_the_audio_access_requested() {
        for (name, label) in [
            ("audio.play", "Plays sounds"),
            ("audio.speak", "Reads text aloud"),
        ] {
            let groups = permission_groups(&["voice.read".into(), name.into()], &[]);
            assert_eq!(groups.len(), 1);
            assert_eq!(groups[0].reach, Reach::Sound);
            assert_eq!(groups[0].lines[1].0, label);
        }
    }

    #[test]
    fn link_previews_require_both_network_and_declared_hosts() {
        let network = ["network".to_owned()];
        let hosts = ["example.com".to_owned(), "*.example.org".to_owned()];
        let labels = |caps: &[String], sites: &[String]| {
            permission_groups(caps, sites)
                .into_iter()
                .flat_map(|group| group.lines)
                .map(|(line, _)| line)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(&network, &hosts),
            [
                "Connects to example.com",
                "Connects to *.example.org",
                "Can request link previews using your Discord account",
            ]
        );
        assert_eq!(labels(&network, &[]), ["Can ask to connect to websites"]);
        assert_eq!(labels(&[], &hosts[..1]), ["Connects to example.com"]);
    }

    #[test]
    fn marketplace_rows_sum_up_what_a_plugin_reaches() {
        let strings = |items: &[&str]| {
            items
                .iter()
                .map(|&item| item.to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            reach(
                &strings(&["messages.read", "messages.intercept"]),
                &strings(&["api.example.com"])
            ),
            "messages, 1 host"
        );
        assert_eq!(reach(&[], &strings(&["a.example", "b.example"])), "2 hosts");
        assert_eq!(reach(&[], &[]), "no permissions");
    }

    #[test]
    fn statuses_and_errors_are_said_plainly() {
        assert_eq!(
            Status::Suspended(Suspension::OutOfMemory).text(),
            "Suspended: ran out of memory"
        );
        assert_eq!(
            FetchError::NoManifest.text(),
            "That repository has no yapfast-plugin.json."
        );
        assert_eq!(
            FetchError::LfsPointer("plugin.js".into()).text(),
            "plugin.js is a Git LFS pointer; check in the file itself."
        );
        assert_eq!(memory(256), ("16 MiB memory limit".into(), Tone::Normal));
        assert_eq!(memory(512).1, Tone::Warning);
    }

    /// Update all brings every plugin with an update to it, except one that
    /// would ask for more than it had, which stays for its own review; the
    /// plugin's switch is as it was.
    #[test]
    fn update_all_updates_those_that_ask_for_nothing_new() {
        let mut fixture = Fixture::new();
        let asking = Installed {
            id: "com.example.asks".into(),
            version: "1.0.0".into(),
            update: Some(Update {
                version: "2.0.0".into(),
                changes: String::new(),
                adds: vec!["net.any".into()],
            }),
            ..Installed::default()
        };
        fixture.view.installed.push(asking);
        let before: Vec<(String, bool)> = fixture
            .view
            .installed
            .iter()
            .map(|plugin| (plugin.id.clone(), plugin.enabled))
            .collect();
        assert!(
            fixture
                .view
                .installed
                .iter()
                .filter(|plugin| plugin.update.is_some())
                .count()
                >= 2
        );
        fixture.request(Request::UpdateAll);
        let waiting: Vec<&str> = fixture
            .view
            .installed
            .iter()
            .filter(|plugin| plugin.update.is_some())
            .map(|plugin| plugin.id.as_str())
            .collect();
        assert_eq!(
            waiting,
            ["com.example.asks"],
            "only the one that asks is left"
        );
        let word_filter = fixture
            .view
            .plugin("com.example.word-filter")
            .expect("installed");
        assert_eq!(word_filter.version, "1.5.0");
        assert_eq!(word_filter.previous.as_deref(), Some("1.4.0"));
        let after: Vec<(String, bool)> = fixture
            .view
            .installed
            .iter()
            .map(|plugin| (plugin.id.clone(), plugin.enabled))
            .collect();
        assert_eq!(before, after, "no switch moved");
    }

    #[test]
    fn the_fixture_installs_from_a_url_only_after_the_review() {
        let mut fixture = Fixture::new();
        let before = fixture.view().installed.len();
        fixture.request(Request::Find {
            url: "https://codeberg.org/someone/lfs".into(),
        });
        assert!(matches!(
            fixture.view().find,
            Find::Failed {
                error: FetchError::LfsPointer(_),
                ..
            }
        ));
        fixture.request(Request::Find {
            url: "http://example.com/plugin".into(),
        });
        assert!(matches!(
            fixture.view().find,
            Find::Failed {
                error: FetchError::NotHttps,
                ..
            }
        ));
        fixture.request(Request::Find {
            url: "https://codeberg.org/someone/auto-reply".into(),
        });
        let Find::Review(review) = &fixture.view().find else {
            panic!("no review");
        };
        assert_eq!(review.name, "Auto Reply");
        assert!(!review.reviewed);
        assert_eq!(fixture.view().installed.len(), before);
        fixture.request(Request::Confirm);
        assert!(matches!(fixture.view().find, Find::Idle));
        assert_eq!(fixture.view().installed.len(), before + 1);
        fixture.request(Request::Uninstall {
            plugin: "com.example.auto-reply".into(),
            delete_data: true,
        });
        assert_eq!(fixture.view().installed.len(), before);
    }

    #[test]
    fn the_catalog_lives_only_while_the_page_is_open() {
        let mut fixture = Fixture::new();
        assert!(matches!(fixture.view().catalog, Catalog::Unloaded));
        fixture.request(Request::LoadCatalog);
        assert!(matches!(fixture.view().catalog, Catalog::Ready(_)));
        fixture.request(Request::Close);
        assert!(matches!(fixture.view().catalog, Catalog::Unloaded));
    }
}
