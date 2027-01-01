//! The events an RPC client can subscribe to.

/// What an event's subscription names besides the event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum About {
    Nothing,
    Guild,
    Channel,
    /// A channel, or whichever the call is in.
    AnyCall,
}

/// Declares [`Evt`] from each event's variant, Discord's name for it, what
/// it's about, and the scopes that let a client have it: any one entry's, all
/// of those it lists. None for those any program on this device may have.
macro_rules! evts {
    ($($variant:ident = $name:literal, $about:ident, [$($scope:literal),*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(super) enum Evt {
            $($variant,)*
        }

        impl Evt {
            pub fn parse(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$variant),)*
                    _ => None,
                }
            }

            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            pub fn about(self) -> About {
                match self {
                    $(Self::$variant => About::$about,)*
                }
            }

            pub fn scopes(self) -> &'static [&'static str] {
                match self {
                    $(Self::$variant => &[$($scope),*],)*
                }
            }
        }
    };
}

evts! {
    CurrentUserUpdate = "CURRENT_USER_UPDATE", Nothing, [];
    RelationshipUpdate = "RELATIONSHIP_UPDATE", Nothing, ["relationships.read"];
    GuildStatus = "GUILD_STATUS", Guild, ["rpc"];
    GuildCreate = "GUILD_CREATE", Nothing, ["rpc"];
    ChannelCreate = "CHANNEL_CREATE", Nothing, ["rpc"];
    VoiceChannelSelect = "VOICE_CHANNEL_SELECT", Nothing, ["rpc"];
    VoiceStateCreate = "VOICE_STATE_CREATE", Channel, ["rpc", "rpc.voice.read"];
    VoiceStateUpdate = "VOICE_STATE_UPDATE", Channel, ["rpc", "rpc.voice.read"];
    VoiceStateDelete = "VOICE_STATE_DELETE", Channel, ["rpc", "rpc.voice.read"];
    VoiceSettingsUpdate = "VOICE_SETTINGS_UPDATE", Nothing, ["rpc", "rpc.voice.read"];
    VoiceConnectionStatus = "VOICE_CONNECTION_STATUS", Nothing, ["rpc", "rpc.voice.read"];
    SpeakingStart = "SPEAKING_START", AnyCall, ["rpc", "rpc.voice.read"];
    SpeakingStop = "SPEAKING_STOP", AnyCall, ["rpc", "rpc.voice.read"];
    MessageCreate = "MESSAGE_CREATE", Channel, ["rpc messages.read"];
    MessageUpdate = "MESSAGE_UPDATE", Channel, ["rpc messages.read"];
    MessageDelete = "MESSAGE_DELETE", Channel, ["rpc messages.read"];
    NotificationCreate = "NOTIFICATION_CREATE", Nothing, ["rpc rpc.notifications.read"];
    ActivityJoin = "ACTIVITY_JOIN", Nothing, [];
    ActivitySpectate = "ACTIVITY_SPECTATE", Nothing, [];
    ActivityJoinRequest = "ACTIVITY_JOIN_REQUEST", Nothing, [];
    ActivityInvite = "ACTIVITY_INVITE", Nothing, [];
    EntitlementCreate = "ENTITLEMENT_CREATE", Nothing, [];
    EntitlementDelete = "ENTITLEMENT_DELETE", Nothing, [];
}

impl Evt {
    /// Made from the account's snapshots.
    pub fn of_snapshots(self) -> bool {
        matches!(
            self,
            Self::CurrentUserUpdate
                | Self::RelationshipUpdate
                | Self::GuildStatus
                | Self::GuildCreate
                | Self::ChannelCreate
        ) || self.voice_state()
    }

    pub fn voice_state(self) -> bool {
        matches!(
            self,
            Self::VoiceStateCreate | Self::VoiceStateUpdate | Self::VoiceStateDelete
        )
    }

    /// Made from the call and the voice settings.
    pub fn of_voice(self) -> bool {
        matches!(
            self,
            Self::VoiceChannelSelect
                | Self::VoiceSettingsUpdate
                | Self::VoiceConnectionStatus
                | Self::SpeakingStart
                | Self::SpeakingStop
        ) || self.voice_state()
    }

    /// Made from the gateway's messages.
    pub fn of_messages(self) -> bool {
        matches!(
            self,
            Self::MessageCreate
                | Self::MessageUpdate
                | Self::MessageDelete
                | Self::NotificationCreate
                | Self::ActivityJoinRequest
                | Self::ActivityInvite
        )
    }

    /// Made from the gateway's other events.
    pub fn of_account(self) -> bool {
        matches!(
            self,
            Self::ChannelCreate | Self::EntitlementCreate | Self::EntitlementDelete
        )
    }
}

/// An event a client subscribed to, and the server or channel it's about.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct Topic {
    pub evt: Evt,
    pub place: Option<String>,
}
