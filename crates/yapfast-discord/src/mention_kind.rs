//! What kind of ping a counted mention is, for the colour of the badge that
//! counts it: Discord is testing badges that tell a mention of the account
//! itself from an @everyone, a role's mention and a low-importance one.
//!
//! Discord's read states carry only a count. The kinds are counted here from
//! the messages as they arrive; a count that came without messages, such as
//! a read state in READY or a message ack from another device, has no kinds
//! and counts as direct, as a mention always showed.

/// How a mention calls on this account, from the least important kind to the
/// most: a badge takes the colour of the most important kind it counts.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum MentionKind {
    /// A mention that still counts but is of little weight: @everyone, @here
    /// or a role's mention in a place this account muted. Discord's data
    /// carries no such flag, so this is the one case Yapfast can tell.
    Low,
    /// @everyone or @here.
    Everyone,
    /// A role this account has.
    Role,
    /// This account by name, a reply that pings it, or a DM.
    Direct,
}

/// A count of mentions with how many are of each kind.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(default)]
pub struct MentionKinds {
    pub direct: u64,
    pub role: u64,
    pub everyone: u64,
    pub low: u64,
}

impl MentionKinds {
    /// `total` mentions of no known kind: direct ones.
    pub const fn of_total(total: u64) -> Self {
        Self {
            direct: total,
            role: 0,
            everyone: 0,
            low: 0,
        }
    }

    /// All the mentions counted.
    pub const fn total(self) -> u64 {
        self.direct + self.role + self.everyone + self.low
    }

    pub const fn is_empty(&self) -> bool {
        self.total() == 0
    }

    /// Counts one more mention of `kind`.
    pub fn add(&mut self, kind: MentionKind) {
        match kind {
            MentionKind::Direct => self.direct += 1,
            MentionKind::Role => self.role += 1,
            MentionKind::Everyone => self.everyone += 1,
            MentionKind::Low => self.low += 1,
        }
    }

    /// The most important kind counted, if any is: the one a badge shows.
    pub fn top(self) -> Option<MentionKind> {
        [
            (self.direct, MentionKind::Direct),
            (self.role, MentionKind::Role),
            (self.everyone, MentionKind::Everyone),
            (self.low, MentionKind::Low),
        ]
        .into_iter()
        .find_map(|(count, kind)| (count > 0).then_some(kind))
    }

    /// These kinds for a count of `total` that Discord, or a cache from
    /// before the kinds, gave: as they are while they add up to it, else
    /// all direct, as nothing says better.
    pub fn matching(self, total: u64) -> Self {
        if self.total() == total {
            self
        } else {
            Self::of_total(total)
        }
    }
}

impl std::ops::AddAssign for MentionKinds {
    fn add_assign(&mut self, other: Self) {
        self.direct += other.direct;
        self.role += other.role;
        self.everyone += other.everyone;
        self.low += other.low;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_top_kind_is_the_most_important_counted() {
        let mut kinds = MentionKinds::default();
        assert_eq!(kinds.top(), None);
        kinds.add(MentionKind::Low);
        assert_eq!(kinds.top(), Some(MentionKind::Low));
        kinds.add(MentionKind::Everyone);
        kinds.add(MentionKind::Everyone);
        assert_eq!(kinds.top(), Some(MentionKind::Everyone));
        kinds.add(MentionKind::Role);
        assert_eq!(kinds.top(), Some(MentionKind::Role));
        kinds.add(MentionKind::Direct);
        assert_eq!(kinds.top(), Some(MentionKind::Direct));
        assert_eq!(kinds.total(), 5, "the count stays the total");
    }

    #[test]
    fn a_count_that_does_not_add_up_is_direct() {
        let kinds = MentionKinds {
            role: 1,
            everyone: 1,
            ..Default::default()
        };
        assert_eq!(kinds.matching(2), kinds);
        assert_eq!(kinds.matching(3), MentionKinds::of_total(3));
        assert_eq!(MentionKinds::default().matching(0), MentionKinds::default());
    }
}
