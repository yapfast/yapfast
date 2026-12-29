//! A channel's member list, as Discord's sidebar shows it: the people who can
//! read the channel, under their highest hoisted role, then online, then
//! offline. Discord sends the rows a client subscribed to in
//! GUILD_MEMBER_LIST_UPDATE events, and keeps them current with operations
//! on those rows.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Instant,
};

use serde_json::Value;

use crate::{
    activity::{Activities, activities},
    collectibles::{Nameplate, Style},
    message::{self, CustomEmoji, Names, Tag},
    ready::Server,
};

/// The rows in one range Discord sends, group headings included, as its
/// client asks for them: `[0, 99]`, `[100, 199]` and on.
pub const ROWS: usize = 100;

/// The ranges a list on screen asks for while its rows `first` to `last`
/// are in view, as Discord's client works them out (module 361610 of its web
/// client): the view and half a view's rows over and under it, in whole
/// ranges, and always the first range.
pub fn ranges(first: usize, last: usize) -> Vec<[usize; 2]> {
    let half = last.saturating_sub(first).div_ceil(2);
    let mut from = first.saturating_sub(half);
    let to = last + half;
    let mut ranges = Vec::new();
    if from > 0 {
        ranges.push([0, ROWS - 1]);
        from = from.max(ROWS);
    }
    from = from / ROWS * ROWS;
    while from <= to {
        ranges.push([from, from + ROWS - 1]);
        from += ROWS;
    }
    ranges
}

/// Where a list's rows fall in a list sized to its full count, as Discord's
/// client lays it out: a heading over each group, then a row for each of
/// its members, whether Discord sent that row or not. Those it didn't show
/// as placeholders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    /// The rows in all, headings included.
    pub total: usize,
    /// Each group's heading: its row, its text with its size, such as
    /// `Online — 12`, and the address of its role's picture.
    pub headings: Vec<(usize, String, Option<Arc<str>>)>,
    /// The row of each member listed, in their order.
    pub members: Vec<usize>,
}

/// One person in the list, ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedMember {
    pub user_id: String,
    /// An application's account.
    pub bot: bool,
    pub name: String,
    pub username: Option<String>,
    /// The address of the avatar Discord shows for them on this server.
    pub avatar: String,
    /// The decoration they wear around their avatar, and the nameplate
    /// behind their row.
    pub decoration: Option<Arc<str>>,
    pub nameplate: Option<Nameplate>,
    /// How they draw their name, when they have a display name style.
    pub style: Option<Style>,
    /// The heading they're listed under, with its size, such as `Mods — 2`.
    pub group: String,
    /// The address of the picture of the role their group is, and of the
    /// highest of their roles that has one.
    pub group_icon: Option<Arc<str>>,
    pub role_icon: Option<Arc<str>>,
    /// The server tag they wear by their name.
    pub tag: Option<Tag>,
    pub presence: Presence,
    /// The RGB colour of their highest coloured role, and where its
    /// gradient ends when that role's name is one.
    pub color: Option<u32>,
    pub color_end: Option<(u32, Option<u32>)>,
    /// Their custom status, else what they're doing, as Discord shows it.
    pub activity: Option<String>,
    /// What they're doing, in full, as their profile shows it.
    pub activities: Activities,
    /// Their roles' ids, shared with [`Names`]; empty outside a server.
    pub roles: Arc<[String]>,
    /// When their timeout ends, in Unix milliseconds, while they're timed
    /// out as far as Yapfast knows.
    pub timed_out_until: Option<u64>,
    /// Since when they've boosted the server, in Unix milliseconds, while
    /// they do, as Discord's member list marks them.
    pub boosting_since: Option<u64>,
}

/// Whether someone is around, as their status dot shows.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Presence {
    Online,
    /// Online, and only on a phone.
    Mobile,
    Idle,
    DoNotDisturb,
    /// Offline or invisible.
    #[default]
    Offline,
}

impl Presence {
    /// Reads a presence object: its status, and from `client_status` whether
    /// they're online only on a phone, which Discord marks with a phone.
    pub fn parse(presence: &Value) -> Self {
        let clients = &presence["client_status"];
        match presence["status"].as_str() {
            Some("online")
                if clients["mobile"] == "online"
                    && clients["desktop"] != "online"
                    && clients["web"] != "online" =>
            {
                Self::Mobile
            }
            Some("online") => Self::Online,
            Some("idle") => Self::Idle,
            Some("dnd") => Self::DoNotDisturb,
            _ => Self::Offline,
        }
    }
}

/// What the list says about one member besides their name.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Person {
    /// Shared with [`Names`] while it knows them.
    roles: Arc<[String]>,
    presence: Presence,
    activity: Option<String>,
    /// Not saved: a game is over by the next start, and the line above
    /// says enough until Discord sends the presence again.
    #[serde(skip)]
    activities: Activities,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Row {
    Group(String),
    Member(String),
    /// A row Discord hasn't sent.
    Unknown,
}

impl Row {
    fn user(&self) -> Option<&str> {
        match self {
            Self::Member(user) => Some(user),
            _ => None,
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct MemberList {
    guild: String,
    /// The channel it shows for, of those sharing it.
    channel: String,
    /// The list's key; see [`Server::readers`]. Channels with the same
    /// readers share a list, and each forum post has its own.
    readers: String,
    /// When Discord last sent anything for it; not saved, so a saved list
    /// is asked for again.
    #[serde(skip)]
    heard: Option<Instant>,
    /// Whether Discord has sent the list yet.
    #[serde(default)]
    synced: bool,
    /// The rows Discord sent, from the first; rows past them, up to the
    /// list's full count, are ones it hasn't sent.
    rows: Vec<Row>,
    /// Each group's size, which may exceed the rows Yapfast asked for.
    counts: HashMap<String, u64>,
    /// The groups in Discord's order, each a heading row and its members'
    /// rows; empty in a list saved before Yapfast kept it.
    #[serde(default)]
    order: Vec<String>,
    /// How many members the list has.
    count: Option<u64>,
    /// The listed members' roles and presence, by user id.
    people: HashMap<String, Person>,
}

impl MemberList {
    pub fn new(guild: String, channel: String, readers: String) -> Self {
        Self {
            guild,
            channel,
            readers,
            heard: None,
            synced: false,
            rows: Vec::new(),
            counts: HashMap::new(),
            order: Vec::new(),
            count: None,
            people: HashMap::new(),
        }
    }

    pub fn guild(&self) -> &str {
        &self.guild
    }

    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// Shows the list for another channel with the same readers.
    pub fn show_for(&mut self, channel: &str) {
        channel.clone_into(&mut self.channel);
    }

    pub fn readers(&self) -> &str {
        &self.readers
    }

    pub fn is_thread(&self) -> bool {
        self.readers.starts_with("thread:")
    }

    /// Whether Discord sent anything for it within `within`.
    pub fn heard_within(&self, within: std::time::Duration) -> bool {
        self.heard.is_some_and(|heard| heard.elapsed() < within)
    }

    /// When it stops being fresh after `within`.
    pub fn stale_at(&self, within: std::time::Duration) -> Option<Instant> {
        self.heard.map(|heard| heard + within)
    }

    /// How many members the list has, once Discord has said.
    pub fn count(&self) -> Option<u64> {
        self.count
    }

    /// Whether it lists `user`.
    pub fn lists(&self, user: &str) -> bool {
        self.people.contains_key(user)
    }

    /// Whether Discord has sent the list yet.
    pub fn synced(&self) -> bool {
        self.synced
    }

    /// How many rows the list has, headings included, sent or not.
    fn total(&self) -> usize {
        total(&self.rows, &self.order, &self.counts)
    }

    /// Keeps only its first range of rows, as a list kept for a channel
    /// shown again has: Discord sends the rest only while it's on screen.
    pub fn first_range(&self) -> Self {
        let rows = self.rows[..self.rows.len().min(ROWS)].to_vec();
        let listed: HashSet<&str> = rows.iter().filter_map(Row::user).collect();
        Self {
            guild: self.guild.clone(),
            channel: self.channel.clone(),
            readers: self.readers.clone(),
            heard: self.heard,
            synced: self.synced,
            counts: self.counts.clone(),
            order: self.order.clone(),
            count: self.count,
            people: self
                .people
                .iter()
                .filter(|(user, _)| listed.contains(user.as_str()))
                .map(|(user, person)| (user.clone(), person.clone()))
                .collect(),
            rows,
        }
    }

    /// Applies one GUILD_MEMBER_LIST_UPDATE, learning the members it carries.
    /// Returns whether this list changed. Updates to other lists, such as the
    /// one of a channel shown before, are left out. A list `on_screen` takes
    /// in every row Discord sends and lets go of those it stops sending, as
    /// Discord's client does; another keeps its first range as last sent.
    pub fn apply(&mut self, data: &Value, names: &mut Names, on_screen: bool) -> bool {
        if data["guild_id"] != self.guild.as_str() || data["id"] != self.readers.as_str() {
            return false;
        }
        let ops = data["ops"].as_array().map_or(&[][..], Vec::as_slice);
        // Operations on rows Yapfast doesn't have yet mean nothing.
        self.synced |= ops.iter().any(|op| op["op"] == "SYNC");
        if !self.synced {
            return false;
        }
        if let Some(count) = data["member_count"].as_u64() {
            self.count = Some(count);
        }
        if let Some(groups) = data["groups"].as_array() {
            let groups: Vec<(String, u64)> = groups
                .iter()
                .filter_map(|group| {
                    Some((group["id"].as_str()?.to_owned(), group["count"].as_u64()?))
                })
                .collect();
            self.order = groups.iter().map(|(id, _)| id.clone()).collect();
            self.counts = groups.into_iter().collect();
        }
        for op in ops {
            let index = op["index"].as_u64().map(|index| index as usize);
            let range = op["range"].as_array().and_then(|range| {
                Some((
                    range.first()?.as_u64()? as usize,
                    range.get(1)?.as_u64()? as usize,
                ))
            });
            match (op["op"].as_str(), index, range) {
                // Rows from `start` on, as Discord's client writes them.
                (Some("SYNC"), _, Some((start, _))) if on_screen || start < ROWS => {
                    let items: Vec<Row> = op["items"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|item| row(&self.guild, item, names, &mut self.people))
                        .collect();
                    let after = start + items.len();
                    if self.rows.len() < after {
                        self.rows.resize(after, Row::Unknown);
                    }
                    self.rows.splice(start..after, items);
                }
                (Some("INSERT"), Some(index), _) if on_screen || index <= self.rows.len() => {
                    let row = row(&self.guild, &op["item"], names, &mut self.people);
                    if self.rows.len() < index {
                        self.rows.resize(index, Row::Unknown);
                    }
                    self.rows.insert(index, row);
                }
                (Some("UPDATE"), Some(index), _) if index < self.rows.len() => {
                    self.rows[index] = row(&self.guild, &op["item"], names, &mut self.people);
                }
                (Some("DELETE"), Some(index), _) if index < self.rows.len() => {
                    self.rows.remove(index);
                }
                // Discord stops sending these rows, as the view scrolls away
                // from them: the list on screen lets them go. Another list's,
                // as when Yapfast subscribes to another channel's, stay as
                // last sent, shown when the channel is again, until a sync.
                (Some("INVALIDATE"), _, Some((start, end))) if on_screen => {
                    let end = (end + 1).min(self.rows.len());
                    if start < end {
                        self.rows[start..end].fill(Row::Unknown);
                    }
                }
                _ => {}
            }
        }
        if !on_screen {
            self.rows.truncate(ROWS);
        }
        if !self.order.is_empty() {
            self.rows.truncate(self.total());
        }
        while self.rows.last() == Some(&Row::Unknown) {
            self.rows.pop();
        }
        self.heard = Some(Instant::now());
        let listed: HashSet<&str> = self.rows.iter().filter_map(Row::user).collect();
        self.people.retain(|user, _| listed.contains(user.as_str()));
        true
    }

    /// Replaces the participants of a subscribed thread, or applies its
    /// membership changes after the initial list has arrived.
    pub fn apply_thread(&mut self, data: &Value, names: &mut Names, snapshot: bool) -> bool {
        let thread = if snapshot {
            &data["thread_id"]
        } else {
            &data["id"]
        };
        if !self.is_thread()
            || data["guild_id"] != self.guild.as_str()
            || thread != self.channel.as_str()
        {
            return false;
        }
        if snapshot {
            let Some(members) = data["members"].as_array() else {
                return false;
            };
            self.rows.clear();
            self.people.clear();
            self.add_thread_members(members, names);
            self.synced = true;
        } else {
            if !self.synced {
                return false;
            }
            if let Some(removed) = data["removed_member_ids"].as_array() {
                for user in removed.iter().filter_map(Value::as_str) {
                    self.people.remove(user);
                }
            }
            self.rows.retain(|row| {
                row.user()
                    .is_some_and(|user| self.people.contains_key(user))
            });
            if let Some(added) = data["added_members"].as_array() {
                self.add_thread_members(added, names);
            }
        }
        // Its rows are its participants; `listing` groups them.
        self.count = Some(self.rows.len() as u64);
        self.heard = Some(Instant::now());
        true
    }

    /// A thread's participants in groups, as Discord's client lists them
    /// (its ThreadMemberListStore and ThreadMemberList): those online under
    /// their highest hoisted role, else Online, then everyone offline; the
    /// groups in their roles' order, each by name, then by id. Its rows,
    /// group order and sizes, as a channel's list keeps them.
    fn thread_groups(
        &self,
        server: Option<&Server>,
        names: &Names,
    ) -> (Vec<Row>, Vec<String>, HashMap<String, u64>) {
        let mut members: Vec<(String, String, &str)> = self
            .rows
            .iter()
            .filter_map(Row::user)
            .map(|user| {
                let person = self.people.get(user);
                let roles = names
                    .shared_roles(&self.guild, user)
                    .or_else(|| person.map(|person| person.roles.clone()))
                    .unwrap_or_default();
                let group = match person.map(|person| person.presence) {
                    None | Some(Presence::Offline) => "offline".to_owned(),
                    Some(_) => server
                        .and_then(|server| server.hoisted_role(&roles))
                        .unwrap_or("online")
                        .to_owned(),
                };
                let name = names
                    .name(&self.guild, user)
                    .unwrap_or_default()
                    .to_lowercase();
                (group, name, user)
            })
            .collect();
        members.sort_by(|a, b| (&a.1, a.2.len(), a.2).cmp(&(&b.1, b.2.len(), b.2)));
        let rank = |group: &str| match group {
            "online" => (1, 0),
            "offline" => (2, 0),
            role => (
                0,
                -server
                    .and_then(|server| server.role_positions.get(role).copied())
                    .unwrap_or_default(),
            ),
        };
        let mut order: Vec<String> = Vec::new();
        let mut counts = HashMap::new();
        for (group, _, _) in &members {
            *counts.entry(group.clone()).or_insert(0) += 1;
            if !order.contains(group) {
                order.push(group.clone());
            }
        }
        order.sort_by_key(|group| rank(group));
        let mut rows = Vec::with_capacity(members.len() + order.len());
        for group in &order {
            rows.push(Row::Group(group.clone()));
            rows.extend(
                members
                    .iter()
                    .filter(|(of, _, _)| of == group)
                    .map(|(_, _, user)| Row::Member((*user).to_owned())),
            );
        }
        (rows, order, counts)
    }

    fn add_thread_members(&mut self, members: &[Value], names: &mut Names) {
        for item in members {
            let Some(user) = item["user_id"].as_str() else {
                continue;
            };
            let known = self.people.contains_key(user);
            if item["member"].is_object() {
                names.learn_member(&self.guild, &item["member"]);
            }
            self.people.insert(
                user.to_owned(),
                person(&self.guild, user, &item["presence"], names),
            );
            if !known {
                self.rows.push(Row::Member(user.to_owned()));
            }
        }
    }

    /// Applies a PRESENCE_UPDATE to a listed member; returns whether it changed.
    pub fn presence(&mut self, data: &Value) -> bool {
        if data["guild_id"] != self.guild.as_str() {
            return false;
        }
        let Some(person) = data["user"]["id"]
            .as_str()
            .and_then(|user| self.people.get_mut(user))
        else {
            return false;
        };
        let presence = Presence::parse(data);
        let activity = activity(&data["activities"]);
        let activities = activities(&data["activities"]);
        let changed = person.presence != presence
            || person.activity != activity
            || person.activities != activities;
        person.presence = presence;
        person.activity = activity;
        person.activities = activities;
        changed
    }

    /// The members in the rows Yapfast has, in Discord's order.
    pub fn members(&self, server: Option<&Server>, names: &Names) -> Vec<ListedMember> {
        self.listing(server, names).0
    }

    /// The members in the rows Yapfast has, in Discord's order, and where
    /// they fall in the list sized to its full count, once Discord has said
    /// its groups.
    pub fn listing(
        &self,
        server: Option<&Server>,
        names: &Names,
    ) -> (Vec<ListedMember>, Option<Rows>) {
        if self.is_thread() {
            let (rows, order, counts) = self.thread_groups(server, names);
            return self.list(&rows, &order, &counts, server, names);
        }
        self.list(&self.rows, &self.order, &self.counts, server, names)
    }

    fn list(
        &self,
        rows: &[Row],
        order: &[String],
        counts: &HashMap<String, u64>,
        server: Option<&Server>,
        names: &Names,
    ) -> (Vec<ListedMember>, Option<Rows>) {
        // Each group's heading row, as Discord's client places them from
        // the groups' sizes.
        let mut headings = Vec::with_capacity(order.len());
        let mut at = 0;
        for id in order {
            headings.push((at, id.as_str()));
            at += counts.get(id).map_or(0, |count| *count as usize) + 1;
        }
        let mut members = Vec::new();
        let mut places = Vec::new();
        let mut next = 0;
        let mut group: Option<(&str, String)> = None;
        for (index, row) in rows.iter().enumerate() {
            if headings.is_empty() {
                if let Row::Group(id) = row {
                    group = Some((id, heading(id, counts, server)));
                }
            } else {
                while next < headings.len() && headings[next].0 <= index {
                    let id = headings[next].1;
                    group = Some((id, heading(id, counts, server)));
                    next += 1;
                }
            }
            match row {
                Row::Group(_) => {}
                // A member where the groups' sizes put a heading is one the
                // groups don't count yet.
                Row::Member(_) if headings.iter().any(|(at, _)| *at == index) => {}
                Row::Member(user) => {
                    places.push(index);
                    let mut person = self.people.get(user).cloned().unwrap_or_default();
                    // GUILD_MEMBER_UPDATE changes them in Names, without
                    // a list operation for the row.
                    if let Some(roles) = names.shared_roles(&self.guild, user) {
                        person.roles = roles;
                    }
                    members.push(ListedMember {
                        user_id: user.clone(),
                        bot: names.is_bot(user),
                        name: names
                            .name(&self.guild, user)
                            .unwrap_or("Discord user")
                            .to_owned(),
                        username: names.username(user).map(str::to_owned),
                        avatar: names.avatar(Some(&self.guild), user),
                        decoration: names.decoration(Some(&self.guild), user),
                        nameplate: names.nameplate(Some(&self.guild), user),
                        style: names.style(Some(&self.guild), user),
                        group: group
                            .as_ref()
                            .map(|(_, heading)| heading.clone())
                            .unwrap_or_default(),
                        group_icon: group
                            .as_ref()
                            .and_then(|(id, _)| server?.group_role_icon(id)),
                        role_icon: server.and_then(|server| server.role_icon(&person.roles)),
                        tag: names.server_tag(user).cloned(),
                        presence: person.presence,
                        color: server.and_then(|server| server.color(&person.roles)),
                        color_end: server.and_then(|server| server.gradient(&person.roles)),
                        activity: person.activity,
                        activities: person.activities,
                        roles: person.roles,
                        timed_out_until: names.timed_out_until(&self.guild, user),
                        boosting_since: names.boosting_since(&self.guild, user),
                    });
                }
                Row::Unknown => {}
            }
        }
        let layout = (!headings.is_empty()).then(|| Rows {
            total: total(rows, order, counts),
            headings: headings
                .iter()
                .map(|(at, id)| {
                    (
                        *at,
                        heading(id, counts, server),
                        server.and_then(|server| server.group_role_icon(id)),
                    )
                })
                .collect(),
            members: places,
        });
        (members, layout)
    }
}

/// How many rows a list has, headings included, sent or not.
fn total(rows: &[Row], order: &[String], counts: &HashMap<String, u64>) -> usize {
    if order.is_empty() {
        return rows.len();
    }
    order
        .iter()
        .map(|group| counts.get(group).map_or(0, |count| *count as usize) + 1)
        .sum()
}

/// A group's heading, with its size once Discord has said it.
fn heading(id: &str, counts: &HashMap<String, u64>, server: Option<&Server>) -> String {
    let name = match id {
        "online" => "Online",
        "offline" => "Offline",
        role => server
            .and_then(|server| server.role_names.get(role))
            .map_or("Members", String::as_str),
    };
    match counts.get(id) {
        Some(count) => format!("{name} — {count}"),
        None => name.to_owned(),
    }
}

/// One row from an item: a group heading, or a member, whose name, roles and
/// presence it learns.
fn row(guild: &str, item: &Value, names: &mut Names, people: &mut HashMap<String, Person>) -> Row {
    if let Some(group) = item["group"]["id"].as_str() {
        return Row::Group(group.to_owned());
    }
    let member = &item["member"];
    let Some(user) = member["user"]["id"].as_str() else {
        return Row::Unknown;
    };
    names.learn_member(guild, member);
    let presence = &member["presence"];
    people.insert(user.to_owned(), person(guild, user, presence, names));
    Row::Member(user.to_owned())
}

fn person(guild: &str, user: &str, presence: &Value, names: &Names) -> Person {
    Person {
        roles: names.shared_roles(guild, user).unwrap_or_default(),
        presence: Presence::parse(presence),
        activity: activity(&presence["activities"]),
        activities: activities(&presence["activities"]),
    }
}

/// What Discord shows under a member's name: their custom status, else what
/// they're playing, streaming, listening to, watching or competing in. A
/// custom emoji starts the status in Discord's markup, `<:name:id>`; see
/// [`status_emoji`].
pub fn activity(activities: &Value) -> Option<String> {
    const CUSTOM: u64 = 4;
    if let Some(custom) = activities
        .as_array()?
        .iter()
        .find(|activity| activity["type"] == CUSTOM)
    {
        let emoji = &custom["emoji"];
        let emoji = match (emoji["name"].as_str(), emoji["id"].as_str()) {
            (name, Some(id)) => Some(format!(
                "<{}:{}:{id}>",
                if emoji["animated"] == true { "a" } else { "" },
                name.unwrap_or("emoji"),
            )),
            (Some(name), None) => Some(name.to_owned()),
            (None, None) => None,
        };
        let text: Vec<&str> = [emoji.as_deref(), custom["state"].as_str()]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect();
        if !text.is_empty() {
            return Some(text.join(" "));
        }
    }
    crate::activity::activities(activities)
        .iter()
        .find_map(crate::activity::Activity::line)
}

/// The custom emoji an [`activity`] starts with, and the words after it.
pub fn status_emoji(activity: &str) -> Option<(CustomEmoji, &str)> {
    let end = activity.strip_prefix('<')?.find('>')? + 2;
    let emoji = message::custom_emoji(&activity[..end]).pop()?;
    Some((emoji, activity[end..].trim_start()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn member(id: &str, name: &str) -> Value {
        json!({"member": {"user": {"id": id, "username": name}, "roles": [], "nick": null}})
    }

    #[test]
    fn thread_member_lists_track_only_their_participants() {
        let mut list = MemberList::new("10".into(), "20".into(), "thread:20".into());
        let mut names = Names::default();
        let joined = |id: &str, name: &str| {
            json!({
                "user_id": id, "member": member(id, name)["member"],
                "presence": {"status": "online"}
            })
        };
        let sync = json!({"guild_id": "10", "thread_id": "20", "members": [joined("2", "Bob")]});
        assert!(list.apply_thread(&sync, &mut names, true));
        assert_eq!(list.count(), Some(1));
        assert_eq!(list.members(None, &names)[0].name, "Bob");
        assert_eq!(list.members(None, &names)[0].presence, Presence::Online);
        assert!(!list.apply_thread(
            &json!({"guild_id": "10", "thread_id": "21", "members": []}),
            &mut names,
            true
        ));
        let change = json!({"guild_id": "10", "id": "20", "added_members": [joined("3", "Carol")], "removed_member_ids": ["2"]});
        assert!(list.apply_thread(&change, &mut names, false));
        assert_eq!(list.count(), Some(1));
        assert_eq!(list.members(None, &names)[0].name, "Carol");
        assert!(!list.lists("2"));
        assert!(
            list.apply_thread(&change, &mut names, false),
            "replayed changes are safe"
        );
        assert_eq!(list.count(), Some(1));
    }

    #[test]
    fn thread_member_lists_group_as_discords_client_does() {
        let mut server = Server::default();
        for (id, name, position, hoist) in [
            ("50", "Mods", 5, true),
            ("60", "Admins", 9, true),
            ("70", "Quiet", 7, false),
        ] {
            server.put_role(&json!({"id": id, "name": name, "position": position, "hoist": hoist}));
        }
        let mut list = MemberList::new("10".into(), "20".into(), "thread:20".into());
        let mut names = Names::default();
        let joined = |id: &str, name: &str, roles: &[&str], status: &str| {
            json!({
                "user_id": id,
                "member": {"user": {"id": id, "username": name}, "roles": roles, "nick": null},
                "presence": {"status": status}
            })
        };
        let sync = json!({"guild_id": "10", "thread_id": "20", "members": [
            joined("1", "zed", &[], "online"),
            joined("2", "Amy", &["50", "60"], "idle"),
            joined("3", "bob", &["50"], "online"),
            joined("4", "Cat", &["70"], "online"),
            joined("5", "al", &["50"], "offline"),
            joined("6", "ann", &["50"], "dnd"),
        ]});
        assert!(list.apply_thread(&sync, &mut names, true));
        let (members, rows) = list.listing(Some(&server), &names);
        let listed: Vec<(&str, &str)> = members
            .iter()
            .map(|member| (member.group.as_str(), member.name.as_str()))
            .collect();
        assert_eq!(
            listed,
            [
                ("Admins — 1", "Amy"),
                ("Mods — 2", "ann"),
                ("Mods — 2", "bob"),
                ("Online — 2", "Cat"),
                ("Online — 2", "zed"),
                ("Offline — 1", "al"),
            ]
        );
        let rows = rows.unwrap();
        assert_eq!(rows.total, 10);
        assert_eq!(rows.members, [1, 3, 4, 6, 7, 9]);
    }

    #[test]
    fn shows_custom_status_before_activities() {
        assert_eq!(
            activity(&json!([
                {"type": 0, "name": "Factorio"},
                {"type": 4, "name": "Custom Status", "state": "brb", "emoji": {"name": "☕", "id": null}},
            ])),
            Some("☕ brb".into())
        );
        assert_eq!(
            activity(&json!([{"type": 4, "state": "hi", "emoji": {"name": "pog", "id": "5"}}])),
            Some("<:pog:5> hi".into())
        );
        assert_eq!(
            activity(
                &json!([{"type": 4, "emoji": {"name": "party", "id": "6", "animated": true}}])
            ),
            Some("<a:party:6>".into()),
            "a custom emoji alone is a status"
        );
        assert_eq!(
            activity(&json!([{"type": 2, "name": "Spotify"}])),
            Some("Listening to Spotify".into())
        );
        assert_eq!(activity(&json!([])), None);
    }

    #[test]
    fn takes_the_custom_emoji_off_a_status() {
        let (emoji, words) = status_emoji("<:pog:5> back soon").expect("an emoji");
        assert_eq!(
            (emoji.name.as_str(), emoji.id.as_str(), words),
            ("pog", "5", "back soon")
        );
        let (emoji, words) = status_emoji("<a:party:6>").expect("an emoji");
        assert!(emoji.animated);
        assert_eq!(words, "");
        assert_eq!(status_emoji("☕ brb"), None);
        assert_eq!(status_emoji("<3 you"), None);
    }

    #[test]
    fn marks_who_is_online_only_on_a_phone() {
        let parse = |status: &str, clients: Value| {
            Presence::parse(&json!({"status": status, "client_status": clients}))
        };
        assert_eq!(
            parse("online", json!({"mobile": "online"})),
            Presence::Mobile
        );
        assert_eq!(
            parse("online", json!({"mobile": "online", "desktop": "idle"})),
            Presence::Mobile,
            "the phone keeps them online"
        );
        assert_eq!(
            parse("online", json!({"mobile": "online", "desktop": "online"})),
            Presence::Online
        );
        assert_eq!(
            parse("online", json!({"mobile": "online", "web": "online"})),
            Presence::Online
        );
        assert_eq!(parse("idle", json!({"mobile": "idle"})), Presence::Idle);
        assert_eq!(
            Presence::parse(&json!({"status": "online"})),
            Presence::Online
        );
    }

    #[test]
    fn follows_syncs_and_row_operations() {
        let mut names = Names::default();
        let mut list = MemberList::new("10".into(), "11".into(), "everyone".into());
        let server = Server {
            id: "10".into(),
            role_names: HashMap::from([("20".into(), "Mods".into())]).into(),
            role_colors: HashMap::from([("20".into(), (1, 0x3498db))]).into(),
            ..Default::default()
        };
        assert!(
            !list.apply(
                &json!({"guild_id": "10", "id": "123", "ops": [{"op": "SYNC", "range": [0, 99], "items": [member("9", "x")]}]}),
                &mut names,
                true,
            ),
            "another channel's list, as one shown before, is left out"
        );
        assert!(
            !list.apply(
                &json!({"guild_id": "10", "id": "everyone", "ops": [{"op": "UPDATE", "index": 0, "item": member("9", "x")}]}),
                &mut names,
                true,
            ),
            "an update before the sync means nothing"
        );
        assert!(!list.synced());
        assert!(list.apply(
            &json!({
                "guild_id": "10", "id": "everyone", "member_count": 3,
                "groups": [{"id": "20", "count": 1}, {"id": "online", "count": 1}, {"id": "offline", "count": 1}],
                "ops": [{"op": "SYNC", "range": [0, 99], "items": [
                    {"group": {"id": "20", "count": 1}},
                    {"member": {"user": {"id": "1", "username": "ann"}, "roles": ["20"],
                                "premium_since": "2024-03-03T12:00:00+00:00",
                                "presence": {"status": "dnd", "activities": [{"type": 0, "name": "Chess"}]}}},
                    {"group": {"id": "online", "count": 1}}, member("2", "bob"),
                    {"group": {"id": "offline", "count": 1}}, member("3", "cat"),
                ]}],
            }),
            &mut names,
            true,
        ));
        assert_eq!(list.count(), Some(3));
        let members = list.members(Some(&server), &names);
        let shown: Vec<_> = members
            .iter()
            .map(|member| (member.name.as_str(), member.group.as_str(), member.presence))
            .collect();
        assert_eq!(
            shown,
            [
                ("ann", "Mods — 1", Presence::DoNotDisturb),
                ("bob", "Online — 1", Presence::Offline),
                ("cat", "Offline — 1", Presence::Offline)
            ]
        );
        assert_eq!(members[0].color, Some(0x3498db));
        assert_eq!(
            (members[0].boosting_since, members[1].boosting_since),
            (Some(1_709_467_200_000), None),
            "Ann boosts the server"
        );
        assert_eq!(members[0].activity.as_deref(), Some("Playing Chess"));
        assert_eq!(members[1].color, None);
        assert!(list.presence(
            &json!({"guild_id": "10", "user": {"id": "2"}, "status": "idle", "activities": []})
        ));
        assert_eq!(
            list.members(Some(&server), &names)[1].presence,
            Presence::Idle
        );
        assert!(members[0].avatar.contains("/embed/avatars/"));

        // Cat comes online, above Bob; the empty offline group goes.
        assert!(list.apply(
            &json!({
                "guild_id": "10", "id": "everyone",
                "groups": [{"id": "20", "count": 1}, {"id": "online", "count": 2}],
                "ops": [
                    {"op": "DELETE", "index": 5},
                    {"op": "DELETE", "index": 4},
                    {"op": "INSERT", "index": 3, "item": member("3", "cat")},
                    {"op": "UPDATE", "index": 2, "item": {"group": {"id": "online", "count": 2}}},
                ],
            }),
            &mut names,
            true,
        ));
        let names_shown: Vec<_> = list
            .members(Some(&server), &names)
            .into_iter()
            .map(|member| (member.name, member.group))
            .collect();
        assert_eq!(
            names_shown,
            [
                ("ann".to_owned(), "Mods — 1".to_owned()),
                ("cat".to_owned(), "Online — 2".to_owned()),
                ("bob".to_owned(), "Online — 2".to_owned())
            ]
        );
        // Yapfast subscribes to another channel's list: Discord stops sending
        // this one, whose rows stay to show it again.
        assert!(list.apply(
            &json!({"guild_id": "10", "id": "everyone", "ops": [{"op": "INVALIDATE", "range": [0, 99]}]}),
            &mut names,
            false,
        ));
        let kept = list.members(Some(&server), &names);
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[1].group, "Online — 2", "the groups' sizes stay");
    }

    #[test]
    fn asks_for_the_ranges_in_view_as_discords_client_does() {
        assert_eq!(ranges(0, 20), [[0, 99]]);
        assert_eq!(ranges(90, 110), [[0, 99], [100, 199]]);
        assert_eq!(ranges(450, 470), [[0, 99], [400, 499]]);
        assert_eq!(ranges(495, 515), [[0, 99], [400, 499], [500, 599]]);
        assert_eq!(ranges(1000, 1006), [[0, 99], [900, 999], [1000, 1099]]);
    }

    #[test]
    fn sizes_the_list_to_its_full_count_and_lets_go_of_rows_scrolled_away() {
        let mut names = Names::default();
        let mut list = MemberList::new("10".into(), "11".into(), "everyone".into());
        let people = |from: usize, to: usize| -> Vec<Value> {
            (from..to)
                .map(|n| member(&(1000 + n).to_string(), &format!("m{n}")))
                .collect()
        };
        let mut first = vec![json!({"group": {"id": "online", "count": 300}})];
        first.extend(people(0, 99));
        assert!(list.apply(
            &json!({
                "guild_id": "10", "id": "everyone", "member_count": 300,
                "groups": [{"id": "online", "count": 300}],
                "ops": [{"op": "SYNC", "range": [0, 99], "items": first}],
            }),
            &mut names,
            true,
        ));
        let (members, rows) = list.listing(None, &names);
        let rows = rows.expect("Discord said the groups");
        assert_eq!(members.len(), 99);
        assert_eq!(rows.total, 301, "a heading and 300 members");
        assert_eq!(rows.headings, [(0, "Online — 300".into(), None)]);
        assert_eq!(rows.members, (1..100).collect::<Vec<_>>());

        // Scrolled down: rows 200 to 299 come, 100 to 199 stay unsent.
        assert!(list.apply(
            &json!({
                "guild_id": "10", "id": "everyone",
                "groups": [{"id": "online", "count": 300}],
                "ops": [{"op": "SYNC", "range": [200, 299], "items": people(199, 299)}],
            }),
            &mut names,
            true,
        ));
        let (members, rows) = list.listing(None, &names);
        let rows = rows.unwrap();
        assert_eq!(members.len(), 199);
        assert_eq!(rows.members[99], 200);
        assert_eq!(members[99].name, "m199");
        assert_eq!(members[99].group, "Online — 300");
        assert!(list.lists("1199"));

        // Back up: Discord stops sending them, and the list lets them go.
        assert!(list.apply(
            &json!({"guild_id": "10", "id": "everyone", "ops": [{"op": "INVALIDATE", "range": [200, 299]}]}),
            &mut names,
            true,
        ));
        let (members, rows) = list.listing(None, &names);
        assert_eq!(members.len(), 99);
        assert_eq!(rows.unwrap().total, 301);
        assert!(!list.lists("1199"));
        assert_eq!(list.rows.len(), 100);

        // A list kept for later keeps its first range alone.
        assert!(list.apply(
            &json!({
                "guild_id": "10", "id": "everyone",
                "ops": [{"op": "SYNC", "range": [200, 299], "items": people(199, 299)}],
            }),
            &mut names,
            true,
        ));
        let kept = list.first_range();
        assert_eq!(kept.rows.len(), 100);
        assert!(!kept.lists("1199") && kept.lists("1000"));
        assert_eq!(kept.listing(None, &names).1.unwrap().total, 301);
    }
}
