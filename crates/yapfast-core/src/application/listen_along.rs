//! Listening along to someone's Spotify, as Discord's Listen Along: their
//! song plays here from where they are in it and follows them until they
//! stop, this player stops, or the person asks. The Discord session does
//! the following and Discord's checks (`yapfast-discord/src/listen_along.rs`);
//! this picks the song to start from among the presences on screen, keeps
//! where it stands, shows Discord's "Sorry pal" dialog when its Premium
//! check refuses, and names the party's listeners for the cards.

use super::*;
use crate::chat::{ListenAlongStart, ListenAlongStatus};

/// Discord's words for a Listen Along on one's own card.
pub const NOT_YOURSELF: &str = "Listen along with someone else, not yourself.";
/// Someone whose Spotify has no song others may play along to.
pub const NOTHING_TO_FOLLOW: &str = "They aren't playing a Spotify song you can listen along to.";
/// Discord's notice after its auto-pause.
pub const AUTO_PAUSED: &str = "Spotify playback paused while transmitting audio.";
/// Where Discord's Upgrade Spotify goes (`SpotifyResourceTypes.PREMIUM_SITE`).
pub const PREMIUM_SITE: &str =
    "https://www.spotify.com/premium/?utm_source=discord&utm_medium=desktop";
/// The "Sorry pal" dialog's words, as Discord's client has them.
pub const NOT_PREMIUM_TITLE: &str = "Record Scratch";
pub const NOT_PREMIUM: &str = "Sorry pal, looks like you aren't a Spotify Premium member! Premium members are able to listen along with other Spotify listeners.";

/// Someone in a Spotify party, for the party's row of listeners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyMember {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
}

impl Application {
    /// Starts listening along to `user`, from the Spotify song their
    /// presence shows. Discord's card can't be clicked on oneself or on a
    /// song nobody can follow, so those do nothing here
    /// ([`Self::listen_along_for`] says why).
    pub(super) fn listen_along(&mut self, user: &str) -> Vec<Effect> {
        self.listen_along_for(user).unwrap_or_default()
    }

    /// [`Self::listen_along`], or Discord's words for why not.
    pub(super) fn listen_along_for(&mut self, user: &str) -> Result<Vec<Effect>, &'static str> {
        if self.state.discord_user.as_deref() == Some(user) {
            return Err(NOT_YOURSELF);
        }
        let (activity, _) = self
            .state
            .spotify_activity_of(user)
            .ok_or(NOTHING_TO_FOLLOW)?;
        let (Some(track), Some(party)) = (
            activity.sync_id.as_deref().filter(|_| activity.sync),
            activity.party_id.as_deref(),
        ) else {
            return Err(NOTHING_TO_FOLLOW);
        };
        let start = ListenAlongStart {
            user: user.to_owned(),
            party: party.to_owned(),
            track: track.to_owned(),
            start_ms: activity.start,
        };
        if self.state.listen_along.host().is_none() {
            self.state.listen_along = ListenAlongStatus::Starting {
                host: user.to_owned(),
            };
        }
        Ok(vec![Effect::Backend(Command::Discord(
            DiscordCommand::ListenAlong(Some(Box::new(start))),
        ))])
    }

    pub(super) fn stop_listen_along(&self) -> Vec<Effect> {
        if self.state.listen_along.host().is_none() {
            return vec![];
        }
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::ListenAlong(None),
        ))]
    }

    /// Discord's Play on Spotify: `user`'s song plays here from its start,
    /// on the active device.
    pub(super) fn play_on_spotify(&self, user: &str) -> Vec<Effect> {
        let Some((activity, _)) = self.state.spotify_activity_of(user) else {
            return vec![];
        };
        let Some(track) = activity.sync_id.as_deref() else {
            return vec![];
        };
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::PlayOnSpotify {
                track: track.to_owned(),
                kind: "track".to_owned(),
                context: None,
            },
        ))]
    }

    /// The session says where listening along stands. Discord's client
    /// says nothing when it ends; a refused Premium check comes as its own
    /// event ([`chat::Event::SpotifyNotPremium`]).
    pub(super) fn listen_along_changed(&mut self, status: ListenAlongStatus) {
        self.state.listen_along = status;
    }

    /// Tells Discord what the plugins change of its Spotify rules, when
    /// that changed: on a plugin's ask, when one stops, and when the
    /// account connects.
    pub(super) fn tell_spotify_overrides(
        &mut self,
        overrides: chat::SpotifyOverrides,
        again: bool,
    ) -> Vec<Effect> {
        if overrides == self.state.spotify_overrides && !again {
            return vec![];
        }
        self.state.spotify_overrides = overrides;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::SpotifyOverrides(overrides),
        ))]
    }

    /// Tells Discord whether this account talks in a call here now, for its
    /// Spotify auto-pause: in a call on this client, speaking.
    pub(super) fn tell_transmitting(&mut self) -> Vec<Effect> {
        let voice = &self.state.voice;
        let talking = voice.active()
            && voice
                .participants
                .iter()
                .any(|person| person.local && person.speaking);
        if talking == self.state.transmitting {
            return vec![];
        }
        self.state.transmitting = talking;
        vec![Effect::Backend(Command::Discord(
            DiscordCommand::Transmitting(talking),
        ))]
    }
}

impl AppState {
    /// `user`'s Spotify activity among the presences kept: friends, the
    /// open room's members, the profiles on screen and this account's
    /// own; with how they're named and pictured.
    pub fn spotify_activity_of(&self, user: &str) -> Option<(&chat::Activity, PartyMember)> {
        self.people_with_spotify()
            .find(|(member, _)| member.id == user)
            .map(|(member, activity)| (activity, member))
    }

    /// Those listening in a Spotify party, the host first: everyone whose
    /// Spotify activity names `party`, among the presences kept.
    pub fn spotify_party(&self, party: &str) -> Vec<PartyMember> {
        let host = party.strip_prefix("spotify:").unwrap_or(party);
        let mut members: Vec<PartyMember> = Vec::new();
        for (member, activity) in self.people_with_spotify() {
            if activity.party_id.as_deref() == Some(party)
                && !members.iter().any(|kept| kept.id == member.id)
            {
                members.push(member);
            }
        }
        members.sort_by_key(|member| member.id != host);
        members
    }

    /// Everyone with a Spotify activity among the presences kept, each
    /// once, with the activity: the live presences (this account, friends,
    /// members) before the profiles on screen.
    fn people_with_spotify(&self) -> impl Iterator<Item = (PartyMember, &chat::Activity)> {
        let own = self.discord_user.as_deref().map(|id| {
            let profile = self.account_profile.as_deref();
            let given =
                |text: Option<&str>| text.filter(|text| !text.is_empty()).map(str::to_owned);
            // As the account's card at the foot of the sidebar names and
            // pictures it, the profile's only where the card has nothing
            // yet. Never the user id: a number is no name, and the face
            // shows its "?" until a name comes.
            let name = given(self.account_name.as_deref())
                .or_else(|| given(profile.map(|profile| profile.name.as_str())))
                .or_else(|| given(self.account_username.as_deref()))
                .unwrap_or_default();
            let avatar = given(self.account_avatar.as_deref())
                .or_else(|| profile.and_then(|profile| profile.avatar.clone()));
            (
                PartyMember {
                    id: id.to_owned(),
                    name,
                    avatar,
                },
                &self.discord_activities,
            )
        });
        let friends = self.friends.iter().map(|friend| {
            (
                PartyMember {
                    id: friend.id.clone(),
                    name: friend.name.clone(),
                    avatar: friend.avatar.clone(),
                },
                &friend.activities,
            )
        });
        let members = self
            .members
            .as_ref()
            .and_then(|members| members.as_ref().ok())
            .into_iter()
            .flat_map(|members| members.iter())
            .map(|member| {
                (
                    PartyMember {
                        id: member.id.clone(),
                        name: member.name.clone(),
                        avatar: member.avatar.clone(),
                    },
                    &member.activities,
                )
            });
        let profiles = [&self.profile, &self.panel_profile]
            .into_iter()
            .filter_map(|view| view.as_deref())
            .map(|view| {
                (
                    PartyMember {
                        id: view.profile.id.clone(),
                        name: view.profile.name.clone(),
                        avatar: view.profile.avatar.clone(),
                    },
                    &view.profile.activities,
                )
            });
        // Live presences first: a profile on screen holds the activities
        // it was fetched with, which a later presence may have changed.
        let mut seen: Vec<String> = Vec::new();
        own.into_iter()
            .chain(friends)
            .chain(members)
            .chain(profiles)
            .filter_map(|(member, activities)| {
                let activity = activities.iter().find(|activity| activity.spotify())?;
                Some((member, activity))
            })
            .filter(move |(member, _)| {
                if seen.contains(&member.id) {
                    false
                } else {
                    seen.push(member.id.clone());
                    true
                }
            })
    }
}
