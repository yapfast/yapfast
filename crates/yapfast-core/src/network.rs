//! Which network a room is on, and what that network lets Yapfast do there.
//! A room's id names its network: Discord's ids are built in
//! [`crate::discord`], and every other id is a Matrix room's. Code that has
//! only an id reads it with [`Network::of`]; a [`crate::chat::ChatRoom`]
//! carries its network and capabilities, which the backend sets.

/// The network a room, a server or a call is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Network {
    #[default]
    Matrix,
    Discord,
    /// Fluxer, whose ids name their account: `f:<account>:g:<guild>:c:<channel>`
    /// and `f:<account>:dm:<channel>`; see [`crate::fluxer`].
    Fluxer,
}

impl Network {
    /// The network a room or server id names.
    pub fn of(id: &str) -> Self {
        if crate::fluxer::is_fluxer_id(id) {
            Self::Fluxer
        } else if id.starts_with(crate::discord::PREFIX) {
            Self::Discord
        } else {
            Self::Matrix
        }
    }

    /// What Yapfast can do in this network's rooms.
    pub const fn capabilities(self) -> Capabilities {
        match self {
            Self::Matrix => Capabilities {
                forward: true,
                spoilers: false,
                categories: false,
                dm_calls: false,
                pins: false,
                search: false,
                group_dms: false,
                threads: false,
            },
            Self::Discord => Capabilities {
                forward: true,
                spoilers: true,
                categories: true,
                dm_calls: true,
                pins: true,
                search: true,
                group_dms: true,
                threads: true,
            },
            // What Fluxer offers once discovery says so; a room whose instance
            // has voice or search turned off hides them, so this is the most it
            // can be rather than the least.
            Self::Fluxer => Capabilities {
                forward: true,
                spoilers: false,
                categories: true,
                dm_calls: true,
                pins: true,
                search: true,
                group_dms: true,
                threads: true,
            },
        }
    }
}

/// What a room's network lets Yapfast do there, for the UI to follow rather
/// than asking which network the room is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Capabilities {
    /// Messages can be forwarded into it, and from it, within its network.
    pub forward: bool,
    /// Its messages hide text between `||` until clicked.
    pub spoilers: bool,
    /// Its server lists channels under categories of its own.
    pub categories: bool,
    /// A DM or group DM has a call of its own.
    pub dm_calls: bool,
    /// A DM, group DM or server text channel lists its pinned messages.
    pub pins: bool,
    /// A DM's, group DM's or server text channel's messages can be searched.
    pub search: bool,
    /// Friends can be added to a DM, which makes a group of it, or to a
    /// group DM.
    pub group_dms: bool,
    /// A server text channel lists its threads, and threads start in it.
    pub threads: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_ids_name_their_network() {
        assert_eq!(Network::of("!room:example.org"), Network::Matrix);
        assert_eq!(Network::of("@ann:example.org"), Network::Matrix);
        assert_eq!(
            Network::of(&crate::discord::room_id("10", "11")),
            Network::Discord
        );
        assert_eq!(
            Network::of(&crate::discord::room_id(crate::discord::DM_GUILD, "20")),
            Network::Discord
        );
        assert_eq!(
            Network::of(&crate::discord::server_id("10")),
            Network::Discord
        );
        assert_eq!(Network::of(""), Network::Matrix);
        assert_eq!(
            Network::of("f:4f1e7f5c-2d3a-4b8e-9c7a-1b2c3d4e5f60:g:10:c:11"),
            Network::Fluxer
        );
    }
}
