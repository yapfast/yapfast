//! Fluxer in the window: the accounts signed in, the rooms they keep, and the
//! timeline each room's messages make.
//!
//! This is the window's own state. Discovery, sign-in and the Gateway are
//! core's, and reach here as messages and events; nothing in this module opens a
//! socket or reads a file.

mod accounts;
mod rooms;

pub use accounts::{CaptchaKind, Identity, Policy, Registration, Section, SignIn, Step};

use rooms::Rooms;
pub use rooms::Row;

use iced::Task;

use crate::app::Message;

/// What the Fluxer section is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// What the person typed into the origin field.
    Origin(String),
    /// The official instance, which fills the field and nothing else.
    Official(String),
    /// Asking the instance what it offers.
    Begin,
    /// What the person typed into the open step's field.
    Typed(String),
    /// The step's button.
    Continue,
    /// Closing the sign-in, which adds nothing.
    Cancel,
    /// Showing a room, which keeps its messages.
    Open(String),
    /// Closing the open room.
    Close,
    /// Signing one account out, by its place in the list.
    Remove(usize),
    /// The allow-local choice, for an instance on this computer's network.
    AllowLocal(bool),
}

/// Everything Fluxer shows in the window.
#[derive(Debug, Default)]
pub struct Fluxer {
    /// The Settings section: accounts, the origin field and the sign-in.
    pub section: Section,
    /// The rooms the accounts know, and the open one's timeline.
    pub rooms: Rooms,
}

impl Fluxer {
    /// A window with no Fluxer account yet.
    #[expect(dead_code, reason = "the window's Fluxer state is built by Default")]
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// What an event did, and what has to happen in the core because of it.
    ///
    /// The sign-in's own steps are returned as a [`Request`], which the window
    /// carries out: this module never calls the network, so a test drives the
    /// whole sign-in with the requests it produces.
    pub fn update(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Origin(text) => self.section.origin = text,
            Event::Official(origin) => {
                self.section.origin = origin;
                self.section.error = None;
            }
            Event::Begin => {
                if let Err(reason) = self.section.begin() {
                    self.section.error = Some(reason);
                }
            }
            Event::Typed(text) => self.section.typed(text),
            Event::Continue => self.section.step_on(),
            Event::Cancel => self.section.cancel(),
            Event::Open(room) => self.rooms.open_room(&room),
            Event::Close => self.rooms.close(),
            Event::Remove(index) => {
                self.section.removed(index);
            }
            Event::AllowLocal(on) => self.section.allow_local = on,
        }
        Task::none()
    }
    /// What the window has to carry out, given where the sign-in is.
    ///
    /// A sign-in that has just been discovered, or has a step that needs the
    /// core, says so here rather than the state machine opening a socket.
    #[must_use]
    pub fn request(&mut self) -> Option<Request> {
        self.section.take_request()
    }
}

/// The account a sign-in at `origin` belongs to.
///
/// The origin decides it, so a sign-in restarted before it finishes settles on
/// the same id rather than making a second account for the same person on the
/// same instance.
#[must_use]
pub fn account_for(origin: &str) -> yapfast_core::fluxer::AccountId {
    yapfast_core::fluxer::AccountId::of(origin)
}

/// The core action a request becomes.
///
/// The sign-in's steps belong to an account's own actor, which is core's, so
/// the window says which account and what was typed and nothing more: a
/// password is never part of an action.
#[must_use]
pub fn action(request: Request) -> yapfast_core::application::Action {
    yapfast_core::application::Action::Fluxer(Box::new(match request {
        Request::Discover {
            origin,
            allow_local,
        } => yapfast_core::application::FluxerAction::Discover {
            origin,
            allow_local,
        },
        Request::SignIn {
            origin,
            account,
            identity,
            password,
        } => yapfast_core::application::FluxerAction::SignIn {
            origin,
            account,
            identity,
            password: yapfast_fluxer::error::Secret::new(password),
        },
        Request::WebAuthn { origin, account } => {
            yapfast_core::application::FluxerAction::WebAuthn { origin, account }
        }
        Request::Rooms(account) => yapfast_core::application::FluxerAction::Rooms(account),
        Request::History(account, room) => {
            yapfast_core::application::FluxerAction::History(account, room)
        }
    }))
}

/// What an account said, put where the window shows it.
///
/// A message belongs to the room its channel names, and is kept only while
/// that room is the one being looked at, which is the same bound the core's
/// tracker keeps.
pub fn apply(fluxer: &mut Fluxer, event: &yapfast_core::fluxer_chat::FluxerEvent) {
    use yapfast_core::fluxer_chat::FluxerEvent;
    match event {
        FluxerEvent::Ready(account) => {
            fluxer.section.connected(*account);
        }
        FluxerEvent::Message {
            account,
            channel,
            message,
        } => {
            let key = room_key(*account, channel);
            fluxer.rooms.message(&key, Row::of(message));
        }
        FluxerEvent::Deleted {
            account,
            channel,
            item,
        } => {
            let key = room_key(*account, channel);
            fluxer.rooms.deleted(&key, item);
        }
        FluxerEvent::Failed { account, reason } => {
            fluxer.section.failed(*account, reason);
        }
        FluxerEvent::BackingOff { account, for_ms } => {
            fluxer.section.waiting(*account, *for_ms);
        }
        FluxerEvent::Stopped { account, reason } => {
            fluxer.section.stopped(*account, reason);
        }
        // The instance described itself: the section asks for a password, with
        // the form the instance's own document calls for.
        FluxerEvent::Discovered {
            origin,
            account,
            identity,
            registration,
            captcha,
            ..
        } => {
            use yapfast_core::fluxer_chat as core;
            fluxer.section.discovered(
                origin,
                Policy {
                    identity: match identity {
                        core::Identity::Username => Identity::Username,
                        core::Identity::Email => Identity::Email,
                        core::Identity::Either => Identity::Either,
                    },
                    registration: match registration {
                        core::Registration::Open => Registration::Open,
                        core::Registration::Invite => Registration::Invite,
                        core::Registration::Closed => Registration::Closed,
                    },
                    captcha: match captcha {
                        core::CaptchaKind::None => CaptchaKind::None,
                        core::CaptchaKind::Altcha => CaptchaKind::Altcha,
                        core::CaptchaKind::Unsupported => CaptchaKind::Unsupported,
                    },
                },
                *account,
            );
        }
        // A second factor is needed before the sign-in can go on.
        FluxerEvent::NeedsMfa { kind, .. } => {
            fluxer.section.needs_mfa(*kind);
        }
        // The account is running and listed.
        FluxerEvent::SignedIn {
            account,
            origin,
            name,
        } => {
            fluxer.section.signed_in_as(*account, origin, name);
        }
        // The sign-in cannot go on, which the section says.
        FluxerEvent::Refused { reason, .. } => {
            fluxer
                .section
                .failed(None::<yapfast_core::fluxer::AccountId>, reason);
        }
        // A room list, which is the section's own.
        FluxerEvent::Rooms { account, guilds } => {
            fluxer.rooms.guilds(*account, guilds);
        }
        // One room's history, kept while that room is the one shown.
        FluxerEvent::History {
            account,
            channel,
            messages,
        } => {
            let key = room_key(*account, channel);
            fluxer
                .rooms
                .history(&key, messages.iter().map(|message| Row::of(message)));
        }
    }
}

/// A room's key: its account and its channel, so two accounts on one instance
/// never share a room.
#[must_use]
pub fn room_key(account: yapfast_core::fluxer::AccountId, channel: &str) -> String {
    format!("{account}:{channel}")
}

/// What the core has to do for the sign-in.
///
/// The sign-in's own steps are core's, so the section says what it needs and
/// the window carries it out. A password never appears here: the account's own
/// actor holds that, and the section only says which account it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Read the instance's discovery document at this origin.
    Discover {
        /// The origin, as it was typed.
        origin: String,
        /// Whether a local instance was allowed.
        allow_local: bool,
    },
    /// Sign in as `account`, with what the person typed into the step.
    SignIn {
        /// The origin.
        origin: String,
        /// Which account the sign-in settles on.
        account: yapfast_core::fluxer::AccountId,
        /// The identity the step was given, which is not a secret.
        identity: String,
        /// The password, which core turns into a `Secret` at the boundary and
        /// spends once. It is never part of a log line or a snapshot.
        password: String,
    },
    /// Ask the platform's authenticator for a security key's answer.
    WebAuthn {
        /// The origin.
        origin: String,
        /// Which account the sign-in is for.
        account: yapfast_core::fluxer::AccountId,
    },
    /// Ask an account for its rooms, which core sends once the room list
    /// lands.
    #[expect(dead_code, reason = "the room list is core's next step")]
    Rooms(yapfast_core::fluxer::AccountId),
    /// Ask an account for a room's history, which core sends once the room
    /// list lands.
    #[expect(dead_code, reason = "the room list is core's next step")]
    History(yapfast_core::fluxer::AccountId, String),
}
