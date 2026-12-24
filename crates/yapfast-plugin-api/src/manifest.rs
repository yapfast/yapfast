//! A plugin's manifest: what it is, what it needs, and what it adds.
//!
//! The manifest is strict JSON, read with the `serde_json` Yapfast already has.
//! Everything the interface shows before a plugin runs — its
//! commands, menu rows, settings — is here, so a plugin that has never been
//! activated still appears.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::API_VERSION;
use crate::capability::{Capability, Permissions};
use crate::ids::PluginId;
use crate::limits;

/// A version as a manifest writes it: `1.4.0`, or `1.4` for `1.4.0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Version {
            major,
            minor,
            patch,
        }
    }

    /// The leading number: two versions with different majors aren't
    /// compatible under a `^` requirement.
    pub const fn major(self) -> u64 {
        self.major
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl FromStr for Version {
    type Err = VersionError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        // A pre-release or build suffix, as in `1.0.0-beta.2`, is compared by
        // its numbers: the plugin system pins commits, not version tags.
        let core = match text.find(['-', '+']) {
            Some(cut) => &text[..cut],
            None => text,
        };
        let mut parts = core.split('.');
        let mut numbers = [0u64; 3];
        let mut seen = 0;
        for (index, part) in parts.by_ref().enumerate() {
            if index >= 3 {
                return Err(VersionError);
            }
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(VersionError);
            }
            numbers[index] = part.parse().map_err(|_| VersionError)?;
            seen = index + 1;
        }
        if seen == 0 {
            return Err(VersionError);
        }
        Ok(Version::new(numbers[0], numbers[1], numbers[2]))
    }
}

/// Why a string isn't a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionError;

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a version is `major.minor[.patch]`, as in 1.4.0")
    }
}

impl std::error::Error for VersionError {}

impl Serialize for Version {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// A dependency requirement, as `^1.2`, `~1.4.0`, `1.4.0` or `*`.
///
/// The plugin system pins commits in the lock file, so requirements are read
/// once, when the graph is built, and compared against the version the
/// dependency's manifest declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionReq {
    pub op: Requirement,
    pub version: Version,
}

/// Which versions a requirement admits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Requirement {
    /// `*`: any version at all.
    Any,
    /// `^1.2.3`: the same major version, at least this one.
    Compatible,
    /// `~1.2.3`: the same major and minor, at least this one.
    Patch,
    /// `=1.2.3`: exactly this one.
    Exact,
}

impl VersionReq {
    /// Any version.
    pub const ANY: VersionReq = VersionReq {
        op: Requirement::Any,
        version: Version::new(0, 0, 0),
    };

    /// Whether `candidate` satisfies this requirement.
    pub fn matches(&self, candidate: Version) -> bool {
        let at_least = candidate >= self.version;
        match self.op {
            Requirement::Any => true,
            Requirement::Exact => candidate == self.version,
            Requirement::Patch => {
                at_least
                    && candidate.major == self.version.major
                    && candidate.minor == self.version.minor
            }
            // A major version of zero is its own compatibility boundary, so
            // `^0.2` admits `0.2.x` alone; the same rule cargo uses.
            Requirement::Compatible if self.version.major == 0 => {
                at_least && candidate.major == 0 && candidate.minor == self.version.minor
            }
            Requirement::Compatible => at_least && candidate.major == self.version.major,
        }
    }
}

impl fmt::Display for VersionReq {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let op = match self.op {
            Requirement::Any => return f.write_str("*"),
            Requirement::Compatible => "^",
            Requirement::Patch => "~",
            Requirement::Exact => "=",
        };
        write!(f, "{op}{}", self.version)
    }
}

impl FromStr for VersionReq {
    type Err = VersionError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if text == "*" {
            return Ok(VersionReq::ANY);
        }
        let (op, rest) = match text.as_bytes().first() {
            Some(b'^') => (Requirement::Compatible, &text[1..]),
            Some(b'~') => (Requirement::Patch, &text[1..]),
            Some(b'=') => (Requirement::Exact, &text[1..]),
            _ => (Requirement::Compatible, text),
        };
        Ok(VersionReq {
            op,
            version: rest.parse()?,
        })
    }
}

impl Serialize for VersionReq {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for VersionReq {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// What wakes a plugin, from its manifest's `activation`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Activation {
    /// Triggers such as `command`, `menu`, `startup` or `event:message_create`.
    #[serde(default)]
    pub on: Vec<String>,
}

impl Activation {
    /// The plugin asks to run at startup.
    pub fn at_startup(&self) -> bool {
        self.on.iter().any(|trigger| trigger == "startup")
    }

    /// The plugin asks to draw under messages on screen, as `yf_decorate`.
    pub fn decorates(&self) -> bool {
        self.on.iter().any(|trigger| trigger == "decorate")
    }

    /// The plugin asks to say how people look, as `yf_identity`: one answer
    /// per person and server, which the parent keeps.
    pub fn identities(&self) -> bool {
        self.on.iter().any(|trigger| trigger == "identity")
    }

    /// The plugin asks to colour code blocks, as `yf_code_block`: one answer per
    /// block, which the parent keeps by the block's content hash.
    pub fn colours_code(&self) -> bool {
        self.on.iter().any(|trigger| trigger == "code")
    }

    /// The plugin asks to badge people in the member list, as
    /// `yf_member_decorate`.
    pub fn decorates_members(&self) -> bool {
        self.on.iter().any(|trigger| trigger == "member.decorate")
    }

    /// The event names this activation subscribes to, without the prefix.
    pub fn events(&self) -> impl Iterator<Item = &str> {
        self.on
            .iter()
            .filter_map(|trigger| trigger.strip_prefix("event:"))
    }
}

/// The memory and quota limits a manifest may raise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Limits {
    /// Pages of guest memory, 64 KiB each.
    pub memory_pages: u32,
    /// An HTTP response's cap, in bytes.
    pub http_response_bytes: u64,
    /// The plugin's storage, in bytes.
    pub storage_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            memory_pages: limits::DEFAULT_MEMORY_PAGES,
            http_response_bytes: limits::MAX_HTTP_RESPONSE_BYTES,
            storage_bytes: limits::DEFAULT_STORAGE_BYTES,
        }
    }
}

/// One option of a command.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandOption {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: OptionKind,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The values a `choice` option admits; empty for every other kind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
}

/// The type of a command option, as the composer parses and checks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionKind {
    String,
    Integer,
    Number,
    Bool,
    /// One of `choices`.
    Choice,
    /// A person, by id.
    Person,
    /// A channel, by id.
    Channel,
}

/// A command the plugin adds to the composer's `/` list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandDecl {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub options: Vec<CommandOption>,
}

/// What a menu row applies to.
///
/// A closed list, so a name outside it is refused while the JSON is read. It is
/// the list of menus the interface has, one for one with
/// `plugins::ui::Target` in yapfast-core, and the match that turns one into the
/// other names every variant: a menu added to one and not the other stops the
/// build rather than being a target a plugin may name and no menu shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuTarget {
    Message,
    User,
    /// Someone's profile.
    UserProfile,
    Channel,
    Thread,
    /// A conversation with several people and no server. Its rows show on
    /// a one-to-one DM's menu too, as every DM was `group_dm` before `dm`
    /// came; a row for group DMs alone says `"when": { "dm": false }`.
    GroupDm,
    /// A conversation with one other person and no server: its row on the
    /// DM home. `user` is the person's own menu.
    Dm,
    Server,
    /// The dropdown in a server's header.
    ServerHeader,
    Role,
    Emoji,
    Sticker,
    Image,
    Stream,
    Game,
    ForumTag,
    Composer,
    Attach,
    /// A folder of servers on the rail.
    Folder,
    /// A Discord channel category in the sidebar.
    Category,
    /// A voice message's menu: its recording.
    VoiceMessage,
    /// A tab of the plugin's own strip (`ui.set_tabs`): the target is the
    /// tab's `id`, and only the plugin whose strip it is sees its rows.
    Tab,
}

/// A menu row the manifest contributes.
///
/// Menus are data, so a row appears without loading any JavaScript; the
/// `when` predicates are a closed set of fields, with no expression language to
/// evaluate.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuDecl {
    pub target: MenuTarget,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The action the plugin receives when the row is chosen.
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<WhenClause>,
}

/// The closed set of conditions a menu row or setting may carry.
///
/// Each field given must match and each left out always does, and the fields are
/// the ones the interface tests (`plugins::ui::When` in yapfast-core): a
/// condition nothing tests would be one a person read in the manifest and never
/// saw applied, so a name outside this set is refused.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WhenClause {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<NetworkName>,
    /// Whether the message or person is the account's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dm: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_attachment: Option<bool>,
    /// Whether the message shows link previews or bots' embeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_embeds: Option<bool>,
    /// Whether the conversation the menu is about is a voice channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_bot: Option<bool>,
    /// A role id the person the menu is about has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// A Discord permission the account holds where the menu is (its server,
    /// or the channel), by its name, such as `kick_members`: one of
    /// [`PERMISSIONS`]. A row for an action the person can't take doesn't
    /// show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<String>,
    /// One of the plugin's own settings, tested as a setting's `when` tests
    /// another: the row shows only while it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting: Option<SettingTest>,
}

/// The Discord permissions a menu row's `when.permission` may name, as
/// Discord's API names them.
pub const PERMISSIONS: [&str; 22] = [
    "create_instant_invite",
    "kick_members",
    "ban_members",
    "moderate_members",
    "manage_roles",
    "manage_channels",
    "manage_guild",
    "change_nickname",
    "manage_nicknames",
    "view_channel",
    "send_messages",
    "read_message_history",
    "manage_messages",
    "manage_threads",
    "connect",
    "mute_members",
    "deafen_members",
    "move_members",
    "view_audit_log",
    "manage_guild_expressions",
    "create_events",
    "administrator",
];

/// A network as a manifest names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkName {
    Discord,
    Matrix,
}

/// The most characters a label can have, on a menu row, a button or the label a
/// `ui` section puts on a built-in row.
///
/// The interface keeps the same number (`plugins::ui::LABEL_CHARS` in
/// yapfast-core) and cuts nothing: a longer label is refused while the manifest
/// is read, because one that won't show is a mistake worth fixing rather than
/// something to draw short.
pub const LABEL_CHARS: usize = 64;

/// The most menu rows, buttons or changes to built-in UI one plugin may add.
///
/// Again the interface's number (`plugins::ui::CHANGES`): a plugin past it is
/// refused rather than silently keeping the first 64, so a manifest that grew
/// by copy and paste is caught before anyone installs it.
pub const CHANGES: usize = 64;

/// A button a plugin puts where Yapfast already draws a row of its own: a
/// `rail_items` entry at the bottom of the server rail, and a `header_buttons`
/// entry in a conversation's header.
///
/// Both are plain data, drawn from the manifest before the plugin has ever run,
/// so both live here with the rest of what a manifest declares. Choosing one
/// sends the plugin its `action`, as a menu row's does, and needs no capability:
/// it is the plugin's own surface.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonDecl {
    pub label: String,
    /// What choosing it tells the plugin, as a plain name.
    pub action: String,
    /// One of Yapfast's icons by name, the same names a widget's `icon`
    /// takes: a header button with one is an icon button, its label the
    /// tooltip, as Yapfast's own header buttons are. An unknown name is left
    /// out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// The most characters in the name a plugin gives a part it draws.
pub const PART_NAME_CHARS: usize = 32;

/// A name a plugin gives what it draws in one slot, from its manifest's
/// `parts`, so the interface knows which of a plugin's parts is on screen and a
/// theme can style it by name.
///
/// The interface knows the part as `<plugin-id>/<name>` ([`part_id`]), so two
/// plugins can't claim one name, and the manifest declares every name before
/// the plugin runs, so no two of one plugin's trees can either. A plugin may
/// give one slot several names; `ui.set_slot` says which one a tree is, and a
/// tree that says none is the first named for its slot. Which slots exist is
/// the interface's to say, as it is for the parts `ui` names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartDecl {
    pub name: String,
    /// The slot it is drawn in, such as `banner` or `dialog`.
    pub slot: String,
}

/// Whether a part's name is one a theme can address: 1 to
/// [`PART_NAME_CHARS`] lowercase letters, digits and `-`, starting with a
/// letter.
pub fn part_name(name: &str) -> bool {
    (1..=PART_NAME_CHARS).contains(&name.len())
        && name.starts_with(|first: char| first.is_ascii_lowercase())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// The id the interface knows a plugin's named part by.
pub fn part_id(plugin: &str, name: &str) -> String {
    format!("{plugin}/{name}")
}

/// Everything wrong with a manifest's `parts`: a name a theme couldn't
/// address, one name twice, a slot that isn't a plain name, or more than
/// [`CHANGES`] of them.
pub fn check_parts(parts: &[PartDecl]) -> Result<(), ManifestError> {
    if parts.len() > CHANGES {
        return Err(ManifestError::TooMany {
            field: "named parts",
        });
    }
    for (index, part) in parts.iter().enumerate() {
        if !part_name(&part.name) {
            return Err(ManifestError::PartName);
        }
        if !plain_id(&part.slot) {
            return Err(ManifestError::Name {
                field: "a part's slot",
            });
        }
        if parts[..index].iter().any(|other| other.name == part.name) {
            return Err(ManifestError::DuplicatePart);
        }
    }
    Ok(())
}

/// A change to one of Yapfast's built-in menu rows, from a manifest's
/// `ui.menu`.
///
/// `row` is the built-in row's id, and the row is hidden, relabelled or moved
/// `before` or `after` another: not both, which the interface refuses on the
/// plugin's page rather than at the manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiRow {
    pub target: MenuTarget,
    /// The built-in row's id, as the interface names it, such as `copy-id`.
    pub row: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<WhenClause>,
}

/// The named parts of the interface a `ui` section hides or replaces.
///
/// The names are the interface's (`plugins::ui::Part` in yapfast-core), which is
/// also where a name it doesn't have is refused, since only it knows which parts
/// exist this build.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiParts {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hide: Vec<String>,
    /// Replacing one needs the plugin's `script` to draw what takes its place.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replace: Vec<String>,
}

/// A manifest's `ui` section: what a plugin changes in the interface Yapfast
/// already draws.
///
/// It is here, with the rest of the manifest, because the interface draws it
/// from the file alone: an install reads this and refuses what it can't draw.
/// Which colours, sizes, parts and built-in rows exist is the interface's own
/// business — it changes with Yapfast, not with the plugin ABI — so a name it
/// doesn't have is refused there, on the plugin's page, with a sentence that
/// says what it knew. Asking for any of it needs `ui.modify`, and a section
/// without that capability changes nothing rather than refusing the plugin.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiDecl {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub menu: Vec<UiRow>,
    #[serde(default, skip_serializing_if = "UiParts::is_empty")]
    pub parts: UiParts,
    /// Colour tokens, by name, as `#rgb`, `#rrggbb` or `#rrggbbaa`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
    /// Sizes, by name, in logical pixels, each clamped to its range.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sizes: BTreeMap<String, f64>,
}

impl UiParts {
    /// Whether it names nothing, which a manifest may leave out entirely.
    pub fn is_empty(&self) -> bool {
        self.hide.is_empty() && self.replace.is_empty()
    }
}

impl UiDecl {
    /// Whether it changes nothing, which a manifest may leave out entirely.
    pub fn is_empty(&self) -> bool {
        self.changes() == 0
    }

    /// How many things the section changes: a row, a part, a colour or a size
    /// each count one against [`CHANGES`].
    pub fn changes(&self) -> usize {
        self.menu.len()
            + self.parts.hide.len()
            + self.parts.replace.len()
            + self.colors.len()
            + self.sizes.len()
    }
}

/// Whether a `bool` is false, which a manifest may leave out.
fn is_false(value: &bool) -> bool {
    !*value
}

/// The type of a generated setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    String,
    /// A string of several lines.
    Text,
    /// `#rrggbb` or `#rrggbbaa`.
    #[serde(alias = "colour")]
    Color,
    /// Someone, a channel, a server or a role, picked from the ones the
    /// account knows; `multiple` picks any number.
    Person,
    Channel,
    Server,
    Role,
    /// A heading over the settings after it, with no value.
    Heading,
    Bool,
    Select,
    Slider,
    Number,
    Integer,
    /// A list of records the person adds to and edits.
    List,
    /// A tree the plugin draws while it runs; it carries no value of its own,
    /// which is why it needs no other field.
    Widget,
}

/// One setting the plugin's page draws for it.
///
/// This mirrors what `crates/yapfast-core/src/plugins/settings.rs` reads, field
/// for field, because two readers of one file must not disagree: the installer
/// validated a narrower shape than the interface drew, so a plugin whose
/// settings were written the way `docs/plugins/settings.md` documents them was
/// refused at install and worked when loaded from a folder. Which kinds accept
/// which fields is the interface's check, and stays there; this is the shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingDecl {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub default: Value,
    /// A select's choices: a value, or a value with a label to show for it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<SettingChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// The step a slider moves in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    /// The longest text a string holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_length: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    /// A regular expression a string must match.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// What to say when a string doesn't match [`SettingDecl::pattern`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pattern_message: Option<String>,
    /// A list's fields: the settings one row holds.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<SettingDecl>,
    /// The most rows a list holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rows: Option<usize>,
    /// Whether this setting is drawn, and whether it can be changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<SettingWhen>,
    /// A picker holds any number of picks rather than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiple: Option<bool>,
    /// A string drawn hidden, as a password is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<bool>,
    /// Kept and written by the plugin, never drawn in the form.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
}

/// One choice in a `select` setting: a bare value, or a value and the label to
/// show for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingChoice {
    Value(String),
    Labelled { value: String, label: String },
}

/// Whether a setting is drawn, and whether it can be changed.
///
/// A plugin states it as tests over its own settings, so a page can hide what
/// does not apply: `show` decides whether the row is there at all, `enable`
/// whether it is there and refused.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingWhen {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<SettingTests>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable: Option<SettingTests>,
}

/// One test, or all of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SettingTests {
    One(SettingTest),
    All(Vec<SettingTest>),
}

/// One test over another setting's value.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingTest {
    /// The key of the setting whose value is tested.
    pub setting: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not: Option<Value>,
    /// A value this one must be one of.
    #[serde(default, rename = "in", skip_serializing_if = "Option::is_none")]
    pub any: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty: Option<bool>,
}

/// What a plugin's hook does when the plugin fails or runs late.
///
/// The default is fail open: the message goes as the person wrote it. A plugin
/// that must stop the send instead — one that encrypts what leaves — says
/// `"on_failure": "block"`, which needs `messages.intercept`, the capability
/// the review dialog already shows in its danger tone. Anything else is refused
/// with the manifest, so a plugin can't become one that stops messages by
/// accident or by an update nobody looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnFailure {
    /// The message goes unchanged, which is what a hook does by default.
    #[default]
    FailOpen,
    /// The chain may stop the send, with a reason the person is shown.
    Block,
}

impl OnFailure {
    /// Whether this is the default, which a manifest may leave out.
    pub fn is_fail_open(&self) -> bool {
        matches!(self, OnFailure::FailOpen)
    }

    /// Whether a hook's `block` outcome is honoured from this plugin.
    pub fn blocks(&self) -> bool {
        matches!(self, OnFailure::Block)
    }
}

/// A plugin, as its `yapfast-plugin.json` declares it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    /// The JSON Schema this file was written against, for an editor.
    ///
    /// It means nothing to Yapfast: it is here so an editor checks the file as
    /// it is typed, which is the same `deny_unknown_fields` strictness moved to
    /// where a misspelled key is cheap to find. Left out when written back.
    #[serde(default, rename = "$schema", skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// The guest ABI and interface version this plugin was built for.
    pub api: u32,
    pub id: PluginId,
    pub name: String,
    pub version: Version,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
    /// Where the source that was reviewed lives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_yapfast: Option<Version>,

    /// The JavaScript module, relative to the manifest. Absent for a plugin
    /// that only sets named points or changes the interface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<PathBuf>,
    /// The pictures and sounds it carries, by the name the plugin uses for
    /// each and its path inside the plugin's folder. Read, measured and sniffed
    /// at install ([`crate::assets`]), and handed to the plugin by name only.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub assets: BTreeMap<String, PathBuf>,

    #[serde(default)]
    pub limits: Limits,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activation: Option<Activation>,
    #[serde(default)]
    pub permissions: Permissions,

    #[serde(default)]
    pub commands: Vec<CommandDecl>,
    /// Rows it adds to the menus of Yapfast's own interface.
    #[serde(default)]
    pub menus: Vec<MenuDecl>,
    /// Buttons it adds to the bottom of the server rail, drawn from the
    /// manifest so they appear without the plugin running.
    #[serde(default)]
    pub rail_items: Vec<ButtonDecl>,
    /// Buttons it adds to a conversation's header, the same way.
    #[serde(default)]
    pub header_buttons: Vec<ButtonDecl>,
    /// What it changes in the interface Yapfast already draws.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui: Option<UiDecl>,
    /// The names it gives what it draws in its slots.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<PartDecl>,
    #[serde(default)]
    pub settings: Vec<SettingDecl>,

    /// What happens when this plugin fails or runs late in a hook.
    #[serde(default, skip_serializing_if = "OnFailure::is_fail_open")]
    pub on_failure: OnFailure,

    /// Plugins this one needs; it activates after them.
    #[serde(default)]
    pub dependencies: BTreeMap<PluginId, VersionReq>,
    /// Plugins this one uses when they are enabled.
    #[serde(default)]
    pub optional_dependencies: BTreeMap<PluginId, VersionReq>,
    /// Named behaviours this plugin switches.
    #[serde(default)]
    pub tweaks: BTreeMap<String, Value>,
    /// Actions the person may bind to keys in Settings → Keybinds:
    /// `keybinds`. The plugin hears the action, never the key.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keybinds: Vec<crate::account::KeybindDecl>,
    /// Yapfast's sound events it plays its own sound for, each naming one of
    /// its sound `assets`: `sounds.replace`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sounds: BTreeMap<String, String>,
    /// The services it signs in to with its own app: `oauth.login`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub oauth: Vec<crate::account::OAuthDecl>,
    /// The clicks on the sidebar's channel and DM rows it takes in place of
    /// opening the room, each one of [`ROW_CLICKS`]: `channels.decorate`. A
    /// plain click always opens the room.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub row_clicks: Vec<String>,
    /// Where a channel, thread or DM row of the sidebar may be dragged for
    /// it, each one of [`ROW_DRAGS`]: `channels.decorate`. The window draws
    /// the drag and the drop zone, and a row let go there reaches the plugin
    /// as `row_drop { room, zone }`, the person's gesture.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub row_drags: Vec<String>,
}

/// The clicks on a sidebar row a plugin may take: with Ctrl (Cmd on a Mac),
/// Shift, Alt, Ctrl and Shift together, or the middle button.
pub const ROW_CLICKS: [&str; 5] = ["ctrl", "shift", "alt", "ctrl+shift", "middle"];

/// Where a sidebar row may be dragged for a plugin: onto the conversation's
/// right half, beside it.
pub const ROW_DRAGS: [&str; 1] = ["beside"];

pub const OLD_API: &str =
    "This API 1 plugin needs a JavaScript update for API 2. Your settings and data are kept.";

impl PluginManifest {
    /// Reads a manifest from its JSON text, refusing one newer than this build.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let manifest: PluginManifest = serde_json::from_str(text).map_err(|error| {
            // Old manifests also have unknown fields. Explain the version change first.
            #[derive(Deserialize)]
            struct Header {
                api: u32,
            }
            match serde_json::from_str::<Header>(text) {
                Ok(Header { api: 1 }) => ManifestError::UnsupportedApi {
                    asked: 1,
                    ours: API_VERSION,
                },
                _ => ManifestError::Json(error),
            }
        })?;
        manifest.problems()?;
        Ok(manifest)
    }

    /// Whether the plugin runs at startup, or must, because it intercepts
    /// outgoing messages before anything else may see them.
    pub fn activates_at_startup(&self) -> bool {
        self.activation.as_ref().is_some_and(Activation::at_startup)
            || self.permissions.allows(Capability::MessagesIntercept)
    }

    /// The capabilities, in the order the review dialog lists them.
    ///
    /// The dialog's lines come from what the manifest declares, so reading one
    /// drops the capabilities this build doesn't check
    /// ([`Capability::is_implemented`]): a line saying a plugin listens to the
    /// microphone, with nothing behind it, is a promise the review can't keep.
    pub fn capabilities(&self) -> Vec<Capability> {
        Capability::ALL
            .into_iter()
            .filter(|capability| {
                capability.is_implemented() && self.permissions.allows(*capability)
            })
            .collect()
    }

    /// Everything wrong with the manifest, as a message names it.
    pub fn problems(&self) -> Result<(), ManifestError> {
        if self.api != API_VERSION {
            return Err(ManifestError::UnsupportedApi {
                asked: self.api,
                ours: API_VERSION,
            });
        }
        check_relative_path(self.script.as_deref(), "script")?;
        check_relative_path(self.icon.as_deref(), "icon")?;
        if self.assets.len() > crate::assets::MAX_ASSETS {
            return Err(ManifestError::TooMany { field: "assets" });
        }
        for (name, path) in &self.assets {
            if !crate::assets::name_ok(name) {
                return Err(ManifestError::Name {
                    field: "an asset's name",
                });
            }
            check_relative_path(Some(path), "assets")?;
        }
        self.check_words()?;
        if self.script.is_none()
            && self.commands.is_empty()
            && self.menus.is_empty()
            && self.rail_items.is_empty()
            && self.header_buttons.is_empty()
            && self.ui.as_ref().is_none_or(UiDecl::is_empty)
            && self.tweaks.is_empty()
            && self.settings.is_empty()
            && self.sounds.is_empty()
        {
            return Err(ManifestError::DoesNothing);
        }
        if !(limits::MIN_MEMORY_PAGES..=limits::MAX_MEMORY_PAGES)
            .contains(&self.limits.memory_pages)
        {
            return Err(ManifestError::MemoryPages {
                asked: self.limits.memory_pages,
            });
        }
        if self.limits.http_response_bytes > limits::MAX_HTTP_RESPONSE_CONSENTED_BYTES
            || self.limits.storage_bytes > limits::MAX_STORAGE_BYTES
        {
            return Err(ManifestError::Quota);
        }
        if self.permissions.local_port.is_some()
            && !self.permissions.allows(Capability::NetworkLocal)
        {
            return Err(ManifestError::PortWithoutCapability);
        }
        self.check_powerful()?;
        self.check_account()?;
        // Stopping a send by failing is a use of the capability that stops one
        // on purpose: a manifest may not claim it with nothing to ask the
        // person for.
        if self.on_failure.blocks() && !self.permissions.allows(Capability::MessagesIntercept) {
            return Err(ManifestError::BlockWithoutCapability);
        }
        if self
            .commands
            .iter()
            .any(|command| command.name.is_empty() || command.description.as_deref() == Some(""))
        {
            return Err(ManifestError::Command);
        }
        self.drawn()?;
        let mut keys: Vec<&str> = self.settings.iter().map(|setting| &*setting.key).collect();
        let count = keys.len();
        keys.sort_unstable();
        keys.dedup();
        if keys.len() != count {
            return Err(ManifestError::DuplicateSetting);
        }
        if self.dependencies.contains_key(&self.id) {
            return Err(ManifestError::DependsOnItself);
        }
        Ok(())
    }

    /// The keybind actions and the sounds a manifest names: each needs its
    /// capability, an action is a plain name with a label the Keybinds page
    /// can show, and a sound replaces one of Yapfast's events with one of the
    /// package's own sound assets.
    fn check_account(&self) -> Result<(), ManifestError> {
        let unpaired = |field: &'static str, capability: &'static str| ManifestError::Unpaired {
            field,
            capability,
        };
        if !self.keybinds.is_empty() && !self.permissions.allows(Capability::Keybinds) {
            return Err(unpaired("keybinds", "keybinds"));
        }
        if !self.row_clicks.is_empty() && !self.permissions.allows(Capability::ChannelsDecorate) {
            return Err(unpaired("row_clicks", "channels.decorate"));
        }
        if !self.row_drags.is_empty() && !self.permissions.allows(Capability::ChannelsDecorate) {
            return Err(unpaired("row_drags", "channels.decorate"));
        }
        for (at, zone) in self.row_drags.iter().enumerate() {
            if !ROW_DRAGS.contains(&zone.as_str()) || self.row_drags[..at].contains(zone) {
                return Err(ManifestError::Name {
                    field: "a row drag's zone, beside,",
                });
            }
        }
        for (at, click) in self.row_clicks.iter().enumerate() {
            if !ROW_CLICKS.contains(&click.as_str()) || self.row_clicks[..at].contains(click) {
                return Err(ManifestError::Name {
                    field: "a row click, one of ctrl, shift, alt, ctrl+shift or middle,",
                });
            }
        }
        let mut actions: Vec<&str> = Vec::new();
        for keybind in &self.keybinds {
            if !plain_id(&keybind.action) || actions.contains(&keybind.action.as_str()) {
                return Err(ManifestError::Name {
                    field: "a keybind's action",
                });
            }
            actions.push(&keybind.action);
            let label = keybind.label.trim();
            if label.is_empty() || crate::text::check(label).is_err() {
                return Err(ManifestError::Label {
                    field: "a keybind's label",
                });
            }
            if keybind
                .default
                .as_deref()
                .is_some_and(|keys| crate::keys::parse(keys).is_none())
            {
                return Err(ManifestError::Text {
                    field: "keybinds[].default",
                    why: "names keys as Ctrl+Shift+X does: Ctrl, Shift, Alt or Super, then \
                          one key, and a key that types needs Ctrl, Alt or Super"
                        .to_owned(),
                });
            }
            if keybind
                .scope
                .as_deref()
                .is_some_and(|scope| !crate::account::KEYBIND_SCOPES.contains(&scope))
            {
                return Err(ManifestError::Name {
                    field: "keybinds[].scope, global or window,",
                });
            }
            if let Some(when) = &keybind.when {
                if !keybind.in_window() {
                    return Err(ManifestError::Text {
                        field: "keybinds[].when",
                        why: "says when a window keybind works, so it needs \"scope\": \"window\""
                            .to_owned(),
                    });
                }
                if when
                    .beside
                    .as_deref()
                    .is_some_and(|beside| !crate::account::KEYBIND_BESIDE.contains(&beside))
                {
                    return Err(ManifestError::Name {
                        field: "keybinds[].when.beside, split,",
                    });
                }
            }
        }
        if !self.oauth.is_empty() && !self.permissions.allows(Capability::OAuthLogin) {
            return Err(unpaired("oauth", "oauth.login"));
        }
        let mut providers: Vec<&str> = Vec::new();
        for service in &self.oauth {
            service.problems().map_err(|why| ManifestError::Text {
                field: "oauth",
                why,
            })?;
            if providers.contains(&service.provider.as_str()) {
                return Err(ManifestError::Text {
                    field: "oauth",
                    why: format!("`{}` is named twice", service.provider),
                });
            }
            if let Some(key) = &service.client_id_setting
                && !self
                    .settings
                    .iter()
                    .any(|setting| &setting.key == key && setting.kind == SettingKind::String)
            {
                return Err(ManifestError::Text {
                    field: "oauth",
                    why: format!(
                        "{}'s `client_id_setting` names `{key}`, which isn't a string setting",
                        service.provider
                    ),
                });
            }
            providers.push(&service.provider);
        }
        if !self.sounds.is_empty() && !self.permissions.allows(Capability::SoundsReplace) {
            return Err(unpaired("sounds", "sounds.replace"));
        }
        for (event, asset) in &self.sounds {
            if !crate::account::SOUND_EVENTS.contains(&event.as_str()) {
                return Err(ManifestError::Text {
                    field: "sounds",
                    why: format!(
                        "`{event}` isn't a sound Yapfast plays; it plays {}",
                        crate::account::SOUND_EVENTS.join(", ")
                    ),
                });
            }
            if !self.assets.contains_key(asset) {
                return Err(ManifestError::Text {
                    field: "sounds",
                    why: format!("`{asset}` isn't one of the manifest's `assets`"),
                });
            }
        }
        Ok(())
    }

    /// The words a plugin is introduced by: its name, which the install
    /// review, the site question and everything it draws show, its description
    /// and its authors. One line each, no character that hides or turns text
    /// around ([`crate::text`]), a name of at most [`crate::text::NAME_CHARS`]
    /// characters, and none that reads as Yapfast's own.
    fn check_words(&self) -> Result<(), ManifestError> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > crate::text::NAME_CHARS {
            return Err(ManifestError::Text {
                field: "name",
                why: format!("must be 1 to {} characters", crate::text::NAME_CHARS),
            });
        }
        crate::text::check(name).map_err(|why| ManifestError::Text {
            field: "name",
            why: why.to_owned(),
        })?;
        if crate::text::reserved(name) {
            return Err(ManifestError::ReservedName);
        }
        if let Some(description) = &self.description {
            if description.chars().count() > DESCRIPTION_CHARS {
                return Err(ManifestError::Text {
                    field: "description",
                    why: format!("must be at most {DESCRIPTION_CHARS} characters"),
                });
            }
            crate::text::check(description).map_err(|why| ManifestError::Text {
                field: "description",
                why: why.to_owned(),
            })?;
        }
        for author in &self.authors {
            if author.chars().count() > AUTHOR_CHARS {
                return Err(ManifestError::Text {
                    field: "authors",
                    why: format!("must each be at most {AUTHOR_CHARS} characters"),
                });
            }
            crate::text::check(author).map_err(|why| ManifestError::Text {
                field: "authors",
                why: why.to_owned(),
            })?;
        }
        Ok(())
    }

    /// Everything wrong with the sections the interface draws from the file
    /// alone: the rows it adds to menus, its rail items and header buttons, and
    /// its `ui` section.
    ///
    /// What is checked here is what would be drawn wrong — a label that won't
    /// show, an id the interface can't look a row up by, more of them than it
    /// draws — because the interface also reads these sections when a folder is
    /// loaded without an install, and a person writing a plugin should hear
    /// about it once, not watch it be silently left out. Which rows, parts,
    /// colours and sizes exist is checked where they are applied, since only the
    /// interface knows what this build has.
    fn drawn(&self) -> Result<(), ManifestError> {
        if self.menus.len() > CHANGES {
            return Err(ManifestError::TooMany { field: "menu rows" });
        }
        for row in &self.menus {
            if !plain_label(&row.label) {
                return Err(ManifestError::Label {
                    field: "a menu row's label",
                });
            }
            if !plain_id(&row.action) {
                return Err(ManifestError::Name {
                    field: "a menu row's action",
                });
            }
            if row
                .when
                .as_ref()
                .and_then(|when| when.permission.as_deref())
                .is_some_and(|permission| !PERMISSIONS.contains(&permission))
            {
                return Err(ManifestError::Name {
                    field: "a menu row's when.permission, a Discord permission such as kick_members,",
                });
            }
        }
        for (field, items) in [
            ("rail items", &self.rail_items),
            ("header buttons", &self.header_buttons),
        ] {
            if items.len() > CHANGES {
                return Err(ManifestError::TooMany { field });
            }
            for item in items {
                if !plain_label(&item.label) {
                    return Err(ManifestError::Label {
                        field: "a button's label",
                    });
                }
                if !plain_id(&item.action) {
                    return Err(ManifestError::Name {
                        field: "a button's action",
                    });
                }
            }
        }
        check_parts(&self.parts)?;
        let Some(ui) = &self.ui else {
            return Ok(());
        };
        if ui.changes() > CHANGES {
            return Err(ManifestError::TooMany {
                field: "changes to the interface",
            });
        }
        for row in &ui.menu {
            if !plain_id(&row.row) {
                return Err(ManifestError::Name {
                    field: "a `ui` row's `row`",
                });
            }
            if let Some(label) = &row.label
                && !plain_label(label)
            {
                return Err(ManifestError::Label {
                    field: "a `ui` row's label",
                });
            }
            for anchor in row.before.iter().chain(row.after.iter()) {
                if !plain_id(anchor) {
                    return Err(ManifestError::Name {
                        field: "a `ui` row's `before` or `after`",
                    });
                }
            }
        }
        for id in ui.parts.hide.iter().chain(ui.parts.replace.iter()) {
            if !plain_id(id) {
                return Err(ManifestError::Name {
                    field: "a part's name",
                });
            }
        }
        for name in ui.colors.keys().chain(ui.sizes.keys()) {
            if !plain_id(name) {
                return Err(ManifestError::Name {
                    field: "a colour's or size's name",
                });
            }
        }
        Ok(())
    }

    /// The powerful tier's fields each go with their capability, and say
    /// something a person can agree to.
    fn check_powerful(&self) -> Result<(), ManifestError> {
        let permissions = &self.permissions;
        let unpaired = |field: &'static str, capability: &'static str| ManifestError::Unpaired {
            field,
            capability,
        };
        if permissions.files.is_some()
            && !permissions.allows(Capability::FsFolder)
            && !permissions.allows(Capability::FsFull)
        {
            return Err(unpaired("permissions.files", "fs.folder` or `fs.full"));
        }
        if let Some(port) = permissions.listen_port {
            if !permissions.allows(Capability::NetListen) {
                return Err(unpaired("permissions.listen-port", "net.listen"));
            }
            if port < 1024 {
                return Err(ManifestError::Text {
                    field: "permissions.listen-port",
                    why: "a port below 1024 needs root; name one from 1024 up, or none".into(),
                });
            }
        }
        if let Some(rate) = permissions.agent_per_minute {
            if !permissions.allows(Capability::MessagesSendAgent) {
                return Err(unpaired(
                    "permissions.agent-per-minute",
                    "messages.send.agent",
                ));
            }
            if !(1..=crate::capability::Permissions::MAX_AGENT_PER_MINUTE).contains(&rate) {
                return Err(ManifestError::Text {
                    field: "permissions.agent-per-minute",
                    why: format!(
                        "it is 1 to {}",
                        crate::capability::Permissions::MAX_AGENT_PER_MINUTE
                    ),
                });
            }
        }
        // Attaching is part of sending: the files go with a message the
        // plugin sends, under the same gesture and the same five in ten
        // seconds, so a plugin that may not send may not attach.
        if permissions.allows(Capability::MessagesAttach)
            && !permissions.allows(Capability::MessagesSend)
        {
            return Err(unpaired("messages.attach", "messages.send"));
        }
        if permissions.socket_local && !permissions.allows(Capability::NetSocket) {
            return Err(unpaired("permissions.socket-local", "net.socket"));
        }
        // An offer opens an app through a scheme, and is asked only about the
        // hosts the review listed: either half missing says nothing a person
        // could agree to.
        if !permissions.link_hosts.is_empty() && !permissions.allows(Capability::LinksOffer) {
            return Err(unpaired("permissions.link-hosts", "links.offer"));
        }
        if permissions.allows(Capability::LinksOffer)
            && (permissions.link_hosts.is_empty() || permissions.schemes.is_empty())
        {
            return Err(ManifestError::Text {
                field: "permissions.link-hosts",
                why: "`links.offer` needs the link hosts it is asked about and the `schemes` \
                      it opens them in"
                    .into(),
            });
        }
        // A picture from the web comes from the hosts the manifest lists, and
        // from nowhere else.
        if permissions.allows(Capability::ImagesWeb) && permissions.network.is_empty() {
            return Err(ManifestError::Text {
                field: "permissions.network",
                why: "`images.web` shows pictures from the hosts in `network`, and it lists none"
                    .into(),
            });
        }
        Ok(())
    }

    /// The file the manifest names, inside the plugin's directory.
    ///
    /// A path that climbs out of it, or is absolute, is a broken manifest or a
    /// hostile one, and either way it's refused before anything is read.
    pub fn resolve(&self, path: &Path) -> Option<PathBuf> {
        let mut out = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Normal(part) => out.push(part),
                // `./plugin.js` reads the same file; anything else is refused.
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return None;
                }
            }
        }
        (!out.as_os_str().is_empty()).then_some(out)
    }
}

/// A label as it can show: plain text on one line, 1 to [`LABEL_CHARS`]
/// characters.
///
/// The interface trims the label it draws (`plugins::ui::label` in yapfast-core);
/// this only refuses one that couldn't be drawn at all.
fn plain_label(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.chars().count() <= LABEL_CHARS && crate::text::check(text).is_ok()
}

/// An action's or a row's id: letters, digits, `-`, `_` and `.`.
///
/// The interface carries a row's action inside `plugin/<index>/<action>`, and
/// looks a built-in row up by its id, so neither can hold anything else.
fn plain_id(id: &str) -> bool {
    (1..=LABEL_CHARS).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

/// Refuses a path that isn't relative and doesn't stay inside the plugin.
fn check_relative_path(path: Option<&Path>, field: &'static str) -> Result<(), ManifestError> {
    let Some(path) = path else {
        return Ok(());
    };
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(ManifestError::Path { field });
    }
    if path.as_os_str().is_empty() {
        return Err(ManifestError::Path { field });
    }
    Ok(())
}

/// Why a manifest was refused.
#[derive(Debug)]
pub enum ManifestError {
    /// Not JSON, or not this shape.
    Json(serde_json::Error),
    /// Built for another version of the plugin API.
    UnsupportedApi {
        asked: u32,
        ours: u32,
    },
    /// A path a plugin names that leaves its own directory.
    Path {
        field: &'static str,
    },
    /// No module and nothing it can do without one.
    DoesNothing,
    /// A memory limit outside the range a manifest may ask for.
    MemoryPages {
        asked: u32,
    },
    /// An HTTP or storage request above what consent may raise the cap to.
    Quota,
    PortWithoutCapability,
    /// A powerful field without the capability it belongs to.
    Unpaired {
        field: &'static str,
        capability: &'static str,
    },
    /// `on_failure: "block"` without the capability that may stop a message.
    BlockWithoutCapability,
    /// A command with no name or an empty description.
    Command,
    /// A label the interface can't draw: empty, over [`LABEL_CHARS`] characters,
    /// or with a line break in it.
    Label {
        field: &'static str,
    },
    /// An action or a row's id that isn't a plain name.
    Name {
        field: &'static str,
    },
    /// More rows, buttons or interface changes than one plugin may add.
    TooMany {
        field: &'static str,
    },
    /// A part's name a theme couldn't address.
    PartName,
    /// Two parts with one name.
    DuplicatePart,
    /// Two settings with one key.
    DuplicateSetting,
    DependsOnItself,
    /// A name, description or author the interface won't show: too long, on
    /// more than one line, or with a character that hides or turns text.
    Text {
        field: &'static str,
        why: String,
    },
    /// A name that reads as Yapfast's own, such as `Yapfast Security`.
    ReservedName,
}

/// The longest a manifest's description may be, in characters.
pub const DESCRIPTION_CHARS: usize = 2000;

/// The longest one author's name may be, in characters.
pub const AUTHOR_CHARS: usize = 64;

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ManifestError::Json(error) => write!(f, "the manifest isn't valid JSON: {error}"),
            ManifestError::UnsupportedApi { asked: 1, .. } => f.write_str(OLD_API),
            ManifestError::UnsupportedApi { asked, ours } => write!(
                f,
                "this plugin is for plugin API {asked}; this Yapfast speaks {ours}"
            ),
            ManifestError::Path { field } => {
                write!(f, "`{field}` must be a path inside the plugin's directory")
            }
            ManifestError::DoesNothing => f.write_str(
                "this plugin has no `script` and adds no command, menu row, button, setting, tweak \
                 or change to the interface",
            ),
            ManifestError::MemoryPages { asked } => write!(
                f,
                "`memory_pages` is {asked}; it must be between {} and {}",
                limits::MIN_MEMORY_PAGES,
                limits::MAX_MEMORY_PAGES
            ),
            ManifestError::Quota => f.write_str("a limit asks for more than consent may allow"),
            ManifestError::Unpaired { field, capability } => {
                write!(f, "`{field}` goes with `{capability}`, which isn't declared")
            }
            ManifestError::PortWithoutCapability => {
                f.write_str("`local-port` needs the `network.local` capability")
            }
            ManifestError::BlockWithoutCapability => {
                f.write_str("`on_failure: \"block\"` needs the `messages.intercept` capability")
            }
            ManifestError::Command => f.write_str("a command needs a name and a description"),
            ManifestError::Label { field } => {
                write!(
                    f,
                    "{field} must be 1 to {LABEL_CHARS} characters on one line"
                )
            }
            ManifestError::Name { field } => write!(
                f,
                "{field} must be a plain name of letters, digits, `-`, `_` and `.`"
            ),
            ManifestError::TooMany { field } => {
                write!(f, "a plugin adds at most {CHANGES} {field}")
            }
            ManifestError::PartName => write!(
                f,
                "a part's name must be 1 to {PART_NAME_CHARS} lowercase letters, digits and `-`, \
                 starting with a letter"
            ),
            ManifestError::DuplicatePart => f.write_str("two parts share a name"),
            ManifestError::DuplicateSetting => f.write_str("two settings share a key"),
            ManifestError::DependsOnItself => f.write_str("a plugin can't depend on itself"),
            ManifestError::Text { field, why } => write!(f, "`{field}` {why}"),
            ManifestError::ReservedName => f.write_str(
                "a plugin's name can't say Yapfast, so nothing a plugin shows reads as Yapfast's own",
            ),
        }
    }
}

impl std::error::Error for ManifestError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            ManifestError::Json(error) => Some(error),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD_FILTER: &str = r#"{
        "api": 2,
        "id": "com.example.word-filter",
        "name": "Word Filter",
        "version": "1.4.0",
        "script": "plugin.js",
        "limits": { "memory_pages": 128 },
        "activation": { "on": ["event:message_create", "command"] },
        "permissions": {
            "capabilities": ["messages.read", "storage"],
            "network": ["api.example.com", "*.cdn.example.com"]
        },
        "commands": [
            { "name": "filter", "description": "Add a word", "options": [
                { "name": "word", "type": "string", "required": true },
                { "name": "mode", "type": "choice", "choices": ["hide", "replace"] } ] }
        ],
        "menus": [
            { "target": "message", "label": "Filter this word", "action": "filter_selected",
              "when": { "network": "discord", "own": false } }
        ],
        "settings": [
            { "key": "replacement", "type": "string", "label": "Replacement text", "default": "***" }
        ]
    }"#;

    #[test]
    fn reads_the_plan_s_example() {
        let manifest = PluginManifest::parse(WORD_FILTER).unwrap();
        assert_eq!(manifest.id.as_str(), "com.example.word-filter");
        assert_eq!(manifest.limits.memory_pages, 128);
        assert_eq!(manifest.commands[0].options[0].kind, OptionKind::String);
        assert!(
            !manifest.activates_at_startup(),
            "activation lists no startup and nothing intercepts"
        );
        assert_eq!(manifest.permissions.network.len(), 2);
        assert!(manifest.permissions.allows(Capability::Storage));
    }

    /// A name is what the install review and the site question show: one
    /// that hides characters, turns the line around or reads as Yapfast's own
    /// is refused, and so is a description that does.
    #[test]
    fn a_name_that_hides_text_or_reads_as_yapfast_is_refused() {
        let named = |name: &str| {
            PluginManifest::parse(&WORD_FILTER.replace(
                "\"name\": \"Word Filter\"",
                &format!("\"name\": {}", serde_json::to_string(name).unwrap()),
            ))
        };
        assert!(named("Word Filter").is_ok());
        for name in [
            "Yapfast",
            "Yapfast Security",
            "Word\u{202E}retliF",
            "Word\u{200B}Filter",
            "",
            &"x".repeat(crate::text::NAME_CHARS + 1),
        ] {
            assert!(named(name).is_err(), "{name:?} is accepted");
        }
        let described = WORD_FILTER.replace(
            "\"name\": \"Word Filter\"",
            "\"name\": \"Word Filter\", \"description\": \"safe\\u202Eevil\"",
        );
        assert!(PluginManifest::parse(&described).is_err());
    }

    #[test]
    fn a_choice_option_names_what_it_admits() {
        let manifest = PluginManifest::parse(WORD_FILTER).unwrap();
        let mode = manifest.commands[0]
            .options
            .iter()
            .find(|option| option.name == "mode")
            .expect("the example declares a choice option");
        assert_eq!(mode.kind, OptionKind::Choice);
        assert_eq!(mode.choices, ["hide", "replace"]);
        assert!(
            manifest.commands[0].options[0].choices.is_empty(),
            "a string option admits anything"
        );
    }

    #[test]
    fn an_intercepting_plugin_starts_with_the_app() {
        let text = WORD_FILTER.replace("\"storage\"", "\"messages.intercept\"");
        let manifest = PluginManifest::parse(&text).unwrap();
        assert!(manifest.activates_at_startup());
    }

    #[test]
    fn refuses_a_newer_api() {
        let text = WORD_FILTER.replace("\"api\": 2", "\"api\": 3");
        assert!(matches!(
            PluginManifest::parse(&text),
            Err(ManifestError::UnsupportedApi { asked: 3, .. })
        ));
    }

    #[test]
    fn a_powerful_field_goes_with_its_capability_and_says_something_agreeable() {
        let with = |permissions: &str| {
            PluginManifest::parse(&format!(
                r#"{{"api":2,"id":"com.example.p","name":"P","version":"1.0.0","script":"p.js",
                    "permissions":{permissions}}}"#
            ))
        };
        assert!(matches!(
            with(r#"{"capabilities":[],"files":{"write":true}}"#),
            Err(ManifestError::Unpaired { .. })
        ));
        assert!(matches!(
            with(r#"{"capabilities":[],"listen-port":8123}"#),
            Err(ManifestError::Unpaired { .. })
        ));
        assert!(
            with(r#"{"capabilities":["net.listen"],"listen-port":80}"#).is_err(),
            "a privileged port"
        );
        assert!(matches!(
            with(r#"{"capabilities":["messages.attach"]}"#),
            Err(ManifestError::Unpaired { .. })
        ));
        assert!(with(r#"{"capabilities":["messages.send.agent"],"agent-per-minute":50}"#).is_err());
        let fine = with(
            r#"{"capabilities":["fs.full","net.listen","messages.send.agent"],
                "files":{"write":true,"scope":"home"},"listen-port":8123,"agent-per-minute":4}"#,
        )
        .expect("a powerful manifest");
        let permissions = &fine.permissions;
        assert_eq!(
            permissions.powerful(),
            [
                Capability::MessagesSendAgent,
                Capability::FsFull,
                Capability::NetListen
            ]
        );
        assert!(
            permissions
                .powerful_sentence(Capability::FsFull)
                .contains("change and delete every file in your home folder")
        );
        assert!(
            permissions
                .powerful_sentence(Capability::MessagesSendAgent)
                .contains("up to 4 a minute")
        );
        assert!(
            Capability::FsFull.is_dangerous() && Capability::NetAny.is_dangerous(),
            "the install dialog shows the tier in red"
        );
        assert!(
            with(r#"{"capabilities":[],"socket-local":true}"#).is_err(),
            "loopback sockets without net.socket"
        );
        let sockets = with(r#"{"capabilities":["net.socket"],"socket-local":true}"#)
            .expect("a socket plugin that reaches this computer");
        assert!(
            sockets
                .permissions
                .powerful_sentence(Capability::NetSocket)
                .contains("apps on this computer"),
            "the red box says loopback is in reach"
        );
    }

    #[test]
    fn an_offer_names_its_link_hosts_and_schemes_and_web_pictures_their_hosts() {
        let with = |permissions: &str| {
            PluginManifest::parse(&format!(
                r#"{{"api":2,"id":"com.example.p","name":"P","version":"1.0.0","script":"p.js",
                    "permissions":{permissions}}}"#
            ))
        };
        assert!(matches!(
            with(r#"{"capabilities":[],"link-hosts":["open.spotify.com"]}"#),
            Err(ManifestError::Unpaired { .. })
        ));
        assert!(
            with(r#"{"capabilities":["links.offer"],"schemes":["spotify"]}"#).is_err(),
            "no link hosts"
        );
        assert!(
            with(r#"{"capabilities":["links.offer"],"link-hosts":["open.spotify.com"]}"#).is_err(),
            "no scheme to open them in"
        );
        let offers = with(
            r#"{"capabilities":["links.offer"],"link-hosts":["open.spotify.com"],"schemes":["spotify"]}"#,
        )
        .expect("an app link plugin");
        assert!(offers.permissions.link_hosts[0].matches("open.spotify.com"));
        assert!(
            with(r#"{"capabilities":["images.web"]}"#).is_err(),
            "web pictures with no host"
        );
        assert!(with(r#"{"capabilities":["images.web"],"network":["i.example.com"]}"#).is_ok());
    }

    #[test]
    fn the_example_plugins_manifests_are_ones_yapfast_reads() {
        for text in [
            include_str!("../../../examples/mcp-bridge/yapfast-plugin.json"),
            include_str!("../../../examples/media-picker/yapfast-plugin.json"),
        ] {
            let manifest = PluginManifest::parse(text).expect("an example manifest");
            assert!(!manifest.permissions.powerful().is_empty());
        }
    }

    #[test]
    fn refuses_a_path_out_of_the_plugin() {
        for script in ["../plugin.js", "/plugin.js", "a/../../plugin.js"] {
            let text = WORD_FILTER.replace("\"plugin.js\"", &format!("\"{script}\""));
            assert!(
                matches!(
                    PluginManifest::parse(&text),
                    Err(ManifestError::Path { field: "script" })
                ),
                "{script} should be refused"
            );
        }
    }

    /// What `parts` declares: names a theme can address, each once.
    #[test]
    fn a_part_is_named_once_in_lowercase_letters_digits_and_dashes() {
        let with = |parts: &str| {
            PluginManifest::parse(&WORD_FILTER.replace(
                "\"settings\": [",
                &format!("\"parts\": {parts},\n\"settings\": ["),
            ))
        };
        let manifest = with(
            r#"[{ "name": "now-playing", "slot": "banner" }, { "name": "queue2", "slot": "dialog" }]"#,
        )
        .unwrap();
        assert_eq!(manifest.parts.len(), 2);
        assert_eq!(
            part_id(manifest.id.as_str(), &manifest.parts[0].name),
            "com.example.word-filter/now-playing"
        );
        let longest = "a".repeat(PART_NAME_CHARS);
        assert!(with(&format!(r#"[{{ "name": "{longest}", "slot": "banner" }}]"#)).is_ok());
        for name in [
            "",
            "Now",
            "2nd",
            "-a",
            "now_playing",
            "now.playing",
            "now playing",
            "é",
            &format!("{longest}a"),
        ] {
            assert!(
                matches!(
                    with(&format!(r#"[{{ "name": "{name}", "slot": "banner" }}]"#)),
                    Err(ManifestError::PartName)
                ),
                "{name:?} should be refused"
            );
        }
        assert!(matches!(
            with(r#"[{ "name": "a", "slot": "banner" }, { "name": "a", "slot": "dialog" }]"#),
            Err(ManifestError::DuplicatePart)
        ));
        assert!(matches!(
            with(r#"[{ "name": "a", "slot": "side panel" }]"#),
            Err(ManifestError::Name {
                field: "a part's slot"
            })
        ));
        assert!(
            with(r#"[{ "name": "a", "slot": "banner", "style": "x" }]"#).is_err(),
            "a part takes no field it doesn't know"
        );
        let many: Vec<String> = (0..=CHANGES)
            .map(|index| format!(r#"{{ "name": "p{index}", "slot": "banner" }}"#))
            .collect();
        assert!(matches!(
            with(&format!("[{}]", many.join(","))),
            Err(ManifestError::TooMany {
                field: "named parts"
            })
        ));
    }

    #[test]
    fn a_host_needs_no_separate_capability() {
        let manifest = PluginManifest::parse(WORD_FILTER).unwrap();
        assert!(manifest.permissions.reaches_network());
        assert!(!manifest.permissions.allows(Capability::Network));
    }

    /// The plan's example plus the sections the interface draws, which the
    /// install path used to refuse as fields it didn't know.
    #[test]
    fn the_sections_the_interface_draws_are_part_of_the_manifest() {
        let text = WORD_FILTER.replace(
            "\"settings\": [",
            r##""rail_items": [{ "label": "Notes", "action": "notes" }],
        "header_buttons": [{ "label": "Summarise", "action": "summarise" }],
        "ui": {
            "menu": [{ "target": "user", "row": "copy-id", "label": "Copy user ID" }],
            "parts": { "hide": ["timeline.typing"] },
            "colors": { "accent": "#7aa2ff" },
            "sizes": { "message-group-gap": 8 }
        },
        "settings": ["##,
        );
        let manifest = PluginManifest::parse(&text).unwrap();
        let ui = manifest.ui.as_ref().expect("its ui section");
        assert_eq!(ui.changes(), 4, "one row, one part, one colour, one size");
        assert_eq!(ui.menu[0].target, MenuTarget::User);
        assert_eq!(manifest.rail_items[0].action, "notes");
        assert_eq!(manifest.header_buttons[0].label, "Summarise");
    }

    /// A plugin that only changes the interface runs no code and adds no row,
    /// and is still a plugin with something to do.
    #[test]
    fn a_plugin_that_only_changes_the_interface_does_something() {
        let text = r##"{
            "api": 2,
            "id": "com.example.accent",
            "name": "Accent",
            "version": "1.0.0",
            "permissions": { "capabilities": ["ui.modify"] },
            "ui": { "colors": { "accent": "#7aa2ff" } },
            "rail_items": [{ "label": "Notes", "action": "notes" }]
        }"##;
        let manifest = PluginManifest::parse(text).unwrap();
        assert_eq!(
            manifest.ui.as_ref().expect("its ui section").colors.len(),
            1
        );
        assert_eq!(manifest.rail_items.len(), 1);
    }

    /// `when` takes the conditions the interface tests, and only those: a
    /// condition nothing looks at would be one a person read and never saw
    /// applied.
    #[test]
    fn a_menu_row_takes_the_conditions_the_interface_tests() {
        let with_role = WORD_FILTER.replace(r#""own": false"#, r#""own": false, "role": "30""#);
        let manifest = PluginManifest::parse(&with_role).unwrap();
        let when = manifest.menus[0].when.as_ref().expect("a condition");
        assert_eq!(when.role.as_deref(), Some("30"));

        let with_link = WORD_FILTER.replace(r#""own": false"#, r#""has_link": true"#);
        assert!(matches!(
            PluginManifest::parse(&with_link),
            Err(ManifestError::Json(_))
        ));
    }

    /// A hook fails open unless the manifest says otherwise, and saying it needs
    /// the capability that may stop a message: a plugin can't start stopping
    /// sends through an update nobody would look twice at.
    #[test]
    fn blocking_on_failure_needs_the_intercept_capability() {
        let refusing = WORD_FILTER.replace(
            "\"permissions\": {",
            "\"on_failure\": \"block\",\n        \"permissions\": {",
        );
        assert!(matches!(
            PluginManifest::parse(&refusing),
            Err(ManifestError::BlockWithoutCapability)
        ));

        // The same manifest with the capability reads, and starts with the app
        // because intercepting is what it asked for.
        let allowed = refusing.replace("\"storage\"", "\"storage\", \"messages.intercept\"");
        let manifest = PluginManifest::parse(&allowed).unwrap();
        assert!(manifest.on_failure.blocks());
        assert!(
            manifest.activates_at_startup(),
            "a hook is ready before the first send"
        );

        // Left out, it is fail open: the message goes as the person wrote it.
        let manifest = PluginManifest::parse(WORD_FILTER).unwrap();
        assert!(manifest.on_failure.is_fail_open());
        assert_eq!(manifest.on_failure, OnFailure::FailOpen);
        // …and a fail-open manifest writes no field at all.
        let text = serde_json::to_string(&manifest).unwrap();
        assert!(!text.contains("on_failure"), "{text}");
    }

    #[test]
    fn refuses_memory_outside_the_range() {
        for pages in [16, 1025] {
            let text = WORD_FILTER.replace(
                "\"memory_pages\": 128",
                &format!("\"memory_pages\": {pages}"),
            );
            assert!(matches!(
                PluginManifest::parse(&text),
                Err(ManifestError::MemoryPages { .. })
            ));
        }
    }

    #[test]
    fn reads_a_manifest_only_plugin() {
        let text = r#"{
            "api": 2,
            "id": "com.example.no-mosaic",
            "name": "No Mosaic",
            "version": "1.0.0",
            "tweaks": { "messages.attachments.mosaic": false }
        }"#;
        let manifest = PluginManifest::parse(text).unwrap();
        assert!(manifest.script.is_none());
        assert_eq!(manifest.limits.memory_pages, limits::DEFAULT_MEMORY_PAGES);
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!("1.4.0".parse::<Version>().unwrap() < "1.10.0".parse().unwrap());
        assert_eq!("1.4".parse::<Version>().unwrap(), Version::new(1, 4, 0));
        assert!("1.4.0-beta.2".parse::<Version>().is_ok());
    }

    #[test]
    fn requirements_admit_what_they_should() {
        let caret: VersionReq = "^1.2".parse().unwrap();
        assert!(caret.matches(Version::new(1, 2, 0)));
        assert!(caret.matches(Version::new(1, 9, 3)));
        assert!(!caret.matches(Version::new(2, 0, 0)));
        assert!(!caret.matches(Version::new(1, 1, 9)));

        let patch: VersionReq = "~1.4.0".parse().unwrap();
        assert!(patch.matches(Version::new(1, 4, 7)));
        assert!(!patch.matches(Version::new(1, 5, 0)));

        let exact: VersionReq = "=1.4.0".parse().unwrap();
        assert!(exact.matches(Version::new(1, 4, 0)));
        assert!(!exact.matches(Version::new(1, 4, 1)));

        let zero: VersionReq = "^0.2".parse().unwrap();
        assert!(zero.matches(Version::new(0, 2, 5)));
        assert!(!zero.matches(Version::new(0, 3, 0)));

        assert!(
            "*".parse::<VersionReq>()
                .unwrap()
                .matches(Version::new(9, 9, 9))
        );
    }

    #[test]
    fn an_oauth_service_needs_its_capability_and_addresses_yapfast_can_use() {
        let with = |capabilities: &str, oauth: &str| {
            PluginManifest::parse(&format!(
                r#"{{"api":2,"id":"com.example.o","name":"O","version":"1.0.0","script":"o.js",
                    "permissions":{{"capabilities":[{capabilities}]}},"oauth":{oauth}}}"#
            ))
        };
        let spotify = r#"[{"provider":"spotify","client_id":"abc123","scopes":["user-read-playback-state"]}]"#;
        assert!(matches!(
            with("", spotify),
            Err(ManifestError::Unpaired { .. })
        ));
        let fine = with(r#""oauth.login""#, spotify).expect("Spotify");
        assert_eq!(
            fine.oauth[0].endpoints(),
            (
                crate::account::SPOTIFY_AUTHORIZE,
                crate::account::SPOTIFY_TOKEN
            )
        );
        for wrong in [
            r#"[{"provider":"spotify","client_id":"has space"}]"#,
            r#"[{"provider":"spotify","client_id":"a","token":"https://evil.example/t"}]"#,
            r#"[{"provider":"own","client_id":"a","authorize":"http://a.example","token":"https://a.example/t"}]"#,
            r#"[{"provider":"spotify","client_id":"a"},{"provider":"spotify","client_id":"b"}]"#,
        ] {
            assert!(with(r#""oauth.login""#, wrong).is_err(), "{wrong}");
        }
        assert!(
            with(
                r#""oauth.login""#,
                r#"[{"provider":"own","client_id":"a","authorize":"https://a.example/auth","token":"https://a.example/token"}]"#
            )
            .is_ok()
        );
        // A service whose own server takes the redirect: no token address.
        let server = with(
            r#""oauth.login""#,
            r#"[{"provider":"reviewdb","client_id":"915703782174752809","scopes":["identify"],
                "authorize":"https://discord.com/oauth2/authorize",
                "redirect":"https://manti.vendicated.dev/api/reviewdb/auth"}]"#,
        )
        .expect("ReviewDB");
        assert!(server.oauth[0].redirect.is_some());
        for wrong in [
            r#"[{"provider":"own","client_id":"a","authorize":"https://a.example/auth","redirect":"http://a.example/r"}]"#,
            r#"[{"provider":"own","client_id":"a","authorize":"https://a.example/auth","redirect":"https://a.example/r","token":"https://a.example/t"}]"#,
            r#"[{"provider":"spotify","client_id":"a","redirect":"https://a.example/r"}]"#,
            r#"[{"provider":"spotify","client_id_setting":"nothing"}]"#,
        ] {
            assert!(with(r#""oauth.login""#, wrong).is_err(), "{wrong}");
        }
        // The person's own app, from a string setting.
        let own = PluginManifest::parse(
            r#"{"api":2,"id":"com.example.o","name":"O","version":"1.0.0","script":"o.js",
                "permissions":{"capabilities":["oauth.login"]},
                "settings":[{"key":"app","type":"string","label":"Your Spotify app's client id"}],
                "oauth":[{"provider":"spotify","client_id_setting":"app"}]}"#,
        )
        .expect("a client id from a setting");
        assert_eq!(own.oauth[0].client_id_setting.as_deref(), Some("app"));
    }

    #[test]
    fn keybinds_and_sounds_need_their_capability_and_their_names() {
        let with = |permissions: &str, rest: &str| {
            PluginManifest::parse(&format!(
                r#"{{"api":2,"id":"com.example.k","name":"K","version":"1.0.0","script":"k.js",
                    "assets":{{"ding":"ding.wav"}},"permissions":{permissions},{rest}}}"#
            ))
        };
        let keybinds = r#""keybinds":[{"action":"next","label":"Next song"}]"#;
        assert!(matches!(
            with(r#"{"capabilities":[]}"#, keybinds),
            Err(ManifestError::Unpaired { .. })
        ));
        let fine = with(r#"{"capabilities":["keybinds"]}"#, keybinds).expect("a keybind");
        assert_eq!(fine.keybinds[0].action, "next");
        assert!(
            with(
                r#"{"capabilities":["keybinds"]}"#,
                r#""keybinds":[{"action":"a","label":"A"},{"action":"a","label":"B"}]"#
            )
            .is_err(),
            "two actions with one name"
        );
        let suggested = with(
            r#"{"capabilities":["keybinds"]}"#,
            r#""keybinds":[{"action":"up","label":"Reply up","default":"Ctrl+Up"}]"#,
        )
        .expect("a keybind with keys suggested");
        assert_eq!(suggested.keybinds[0].default.as_deref(), Some("Ctrl+Up"));
        assert!(
            matches!(
                with(
                    r#"{"capabilities":["keybinds"]}"#,
                    r#""keybinds":[{"action":"x","label":"X","default":"X"}]"#
                ),
                Err(ManifestError::Text { .. })
            ),
            "a key that types, alone"
        );
        let sounds = r#""sounds":{"message":"ding"}"#;
        assert!(matches!(
            with(r#"{"capabilities":[]}"#, sounds),
            Err(ManifestError::Unpaired { .. })
        ));
        assert!(with(r#"{"capabilities":["sounds.replace"]}"#, sounds).is_ok());
        assert!(
            with(
                r#"{"capabilities":["sounds.replace"]}"#,
                r#""sounds":{"message":"missing"}"#
            )
            .is_err(),
            "a sound that isn't an asset"
        );
        assert!(
            with(
                r#"{"capabilities":["sounds.replace"]}"#,
                r#""sounds":{"login":"ding"}"#
            )
            .is_err(),
            "an event Yapfast has no sound for"
        );
        assert!(
            with(
                r#"{"capabilities":["messages.attach","messages.send"]}"#,
                r#""tweaks":{}"#
            )
            .is_ok(),
            "attaching needs sending, and no folder"
        );
    }
}
