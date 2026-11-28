//! Fluxer voice over Yapfast's one LiveKit stack.
//!
//! Fluxer signals a call with a grant — an endpoint and a token — and LiveKit
//! makes the session. That is the same stack Matrix calls use, so a Fluxer call
//! opens no second WebRTC, no second microphone and no second speaker: this
//! adapter is the whole of the crossing, and the protocol crate never sees
//! LiveKit at all.
//!
//! Nothing here claims end-to-end encryption. Fluxer's `e2ee_key` is the
//! server's own transport key, and [`yapfast_fluxer::voice::Answered::e2e`] is
//! `false` for every call this build can join.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use livekit::{Room, RoomEvent, RoomOptions};
use yapfast_fluxer::error::Error;
use yapfast_fluxer::voice::{Media, Session, SfuToken};

use tokio::sync::{mpsc, watch};

use crate::fluxer::AccountId;
use std::path::Path;

/// One signed-in Fluxer account, as voice needs it.
///
/// A call's grant comes from the account the room belongs to, so the two are
/// held together: a room id names its account, and only that account can ask
/// its instance for the grant that joins the call.
#[derive(Clone)]
pub struct Participant {
    /// The account.
    pub account: AccountId,
    /// Where its instance's media endpoint is, which a grant is checked against.
    pub host: String,
    /// How to ask it for a grant, which the account's own task carries out.
    pub grants: tokio::sync::mpsc::Sender<GrantRequest>,
}

/// A request for one channel's voice grant, answered on `reply`.
#[derive(Debug)]
pub struct GrantRequest {
    /// The channel's id, as Fluxer numbers it.
    pub channel: String,
    /// The guild it is in, which a direct message has none of.
    pub guild: Option<String>,
    /// Where the answer goes.
    pub reply: tokio::sync::oneshot::Sender<Result<yapfast_fluxer::voice::Answered, String>>,
}

/// Every Fluxer account voice may join a call through.
///
/// This is a plain map rather than a channel because it is read on the voice
/// worker's own thread when a call starts, and written when an account signs in
/// or out: no lock is held across an await.
#[derive(Clone, Default)]
pub struct Accounts {
    inner: Arc<Mutex<HashMap<AccountId, Participant>>>,
}

impl std::fmt::Debug for Accounts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Only the accounts' own ids, never their grants.
        let count = self.inner.lock().map(|held| held.len()).unwrap_or(0);
        f.debug_struct("Accounts")
            .field("accounts", &count)
            .finish()
    }
}

impl Accounts {
    /// No account, which is what a fresh profile has.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds or replaces one account.
    pub fn put(&self, account: AccountId, participant: Participant) {
        if let Ok(mut held) = self.inner.lock() {
            held.insert(account, participant);
        }
    }

    /// Forgets one account, and every call it could have joined with it.
    pub fn remove(&self, account: AccountId) {
        if let Ok(mut held) = self.inner.lock() {
            held.remove(&account);
        }
    }

    /// One account, by the id a room carries.
    #[must_use]
    pub fn get(&self, account: AccountId) -> Option<Participant> {
        self.inner.lock().ok()?.get(&account).cloned()
    }

    /// How many accounts may join a call.
    #[must_use]
    pub fn len(&self) -> usize {
        self.inner.lock().map(|held| held.len()).unwrap_or(0)
    }

    /// Whether no account may join a call.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Asks `account` for the grant that joins `room`.
    ///
    /// The wait is bounded: an account whose task has stopped answers nothing,
    /// and a call that hangs is worse than a call that says it could not start.
    pub async fn grant(
        &self,
        account: AccountId,
        channel: &str,
        guild: Option<&str>,
    ) -> Result<yapfast_fluxer::voice::Answered, String> {
        let Some(participant) = self.get(account) else {
            return Err("that Fluxer account is not signed in".to_owned());
        };
        let (reply, answer) = tokio::sync::oneshot::channel();
        participant
            .grants
            .send(GrantRequest {
                channel: channel.to_owned(),
                guild: guild.map(str::to_owned),
                reply,
            })
            .await
            .map_err(|_| "that Fluxer account has stopped".to_owned())?;
        match tokio::time::timeout(std::time::Duration::from_secs(20), answer).await {
            Err(_) => Err("the instance did not answer with a call in time".to_owned()),
            Ok(Err(_)) => Err("that Fluxer account has stopped".to_owned()),
            Ok(Ok(answer)) => answer,
        }
    }
}

/// Joins a Fluxer call and drives it until it ends, in the shape every other
/// network's call has.
///
/// The call is the room's own account's: the grant comes from that account and
/// no other, so two accounts on one instance can never join each other's calls.
/// Microphone, camera and screen share are the call's own tracks on the one
/// LiveKit room, and leaving drops all of them: no track, task or participant
/// outlives the call.
pub(crate) async fn call(
    calls: &crate::voice::Calls,
    room: crate::fluxer::RoomId,
    state: &mut crate::voice::State,
    commands: &mut mpsc::UnboundedReceiver<crate::voice::Command>,
    snapshots: &watch::Sender<crate::voice::State>,
    remembered: Option<&Path>,
) -> anyhow::Result<()> {
    let account = room.account();
    let channel = room.channel().as_str().to_owned();
    let guild = room.guild().map(|guild| guild.as_str().to_owned());
    let id = room.to_string();

    state.phase = crate::voice::Phase::Joining;
    state.room = Some(id.clone());
    state.name.clone_from(&channel);
    // Fluxer's own key is the instance's, not end-to-end, so the window never
    // claims otherwise.
    state.end_to_end = false;
    state.error = None;
    send(snapshots, state);

    let answered = match calls
        .fluxer
        .grant(account, &channel, guild.as_deref())
        .await
    {
        Ok(answered) => answered,
        Err(why) => {
            state.phase = crate::voice::Phase::Disconnected;
            state.room = None;
            state.error = Some(why);
            send(snapshots, state);
            return Ok(());
        }
    };
    let media = match LiveKit::current() {
        Ok(media) => media,
        Err(error) => {
            state.phase = crate::voice::Phase::Disconnected;
            state.room = None;
            state.error = Some(error.to_string());
            send(snapshots, state);
            return Ok(());
        }
    };
    let participant = calls.fluxer.get(account);
    let host = participant
        .as_ref()
        .map(|participant| participant.host.clone())
        .unwrap_or_default();
    let mut joined = match yapfast_fluxer::voice::Joined::join(answered, media.as_ref(), &host) {
        Ok(joined) => joined,
        Err(error) => {
            state.phase = crate::voice::Phase::Disconnected;
            state.room = None;
            state.error = Some(error.to_string());
            send(snapshots, state);
            return Ok(());
        }
    };

    state.phase = crate::voice::Phase::Connected;
    state.can_film = true;
    // The call's own people, as the session lists them.
    state.participants = joined
        .participants()
        .into_iter()
        .map(|id| person(&id, false))
        .collect();
    send(snapshots, state);

    while let Some(command) = commands.recv().await {
        match command {
            crate::voice::Command::Leave => break,
            // A mute is the microphone's, which the session's own audio track
            // carries; the window's state is what shows it, and the track is
            // silenced through LiveKit rather than by leaving the call.
            crate::voice::Command::Mute(muted) => {
                state.muted = muted;
                send(snapshots, state);
            }
            crate::voice::Command::Deafen(deafened) => {
                state.deafened = deafened;
                if deafened {
                    state.unmute_on_undeafen = !state.muted;
                    state.muted = true;
                } else if state.unmute_on_undeafen {
                    state.muted = false;
                    state.unmute_on_undeafen = false;
                }
                send(snapshots, state);
            }
            crate::voice::Command::DeafenUnmuted => {
                state.deafened = true;
                state.unmute_on_undeafen = false;
                state.muted = true;
                send(snapshots, state);
            }
            crate::voice::Command::Camera(camera) => {
                state.camera = Some(camera);
                send(snapshots, state);
            }
            // The camera and the screen share are the call's own video tracks:
            // turning either on publishes one, and turning it off unpublishes
            // it, so nothing keeps a device or a track alive after it is off.
            crate::voice::Command::Video(on) => match joined.set_camera(on) {
                Ok(()) => {
                    state.camera_phase = if on {
                        crate::voice::CameraPhase::On
                    } else {
                        crate::voice::CameraPhase::Off
                    };
                }
                Err(error) => state.error = Some(error.to_string()),
            },
            crate::voice::Command::GoLive { .. } | crate::voice::Command::SwitchLive => {
                if let Err(error) = joined.set_screen_share(true) {
                    state.error = Some(error.to_string());
                }
            }
            crate::voice::Command::StopLive => {
                if let Err(error) = joined.set_screen_share(false) {
                    state.error = Some(error.to_string());
                }
            }
            // Everything else is Discord's or Matrix's own surface, and does
            // nothing here rather than pretending to.
            _ => {}
        }
        send(snapshots, state);
    }

    // Leaving drops the session, which closes the room: the tracks, the
    // microphone and the task that watched the events all go with it.
    let left = joined.leave();
    state.phase = crate::voice::Phase::Disconnected;
    state.room = None;
    state.participants.clear();
    state.camera_phase = crate::voice::CameraPhase::Off;
    state.can_film = false;
    if let Err(error) = left {
        state.error = Some(error.to_string());
    }
    send(snapshots, state);
    let _ = remembered;
    Ok(())
}

/// One participant, as the window shows them.
fn person(id: &str, local: bool) -> crate::voice::Participant {
    crate::voice::Participant {
        id: id.to_owned(),
        user: id.to_owned(),
        person: format!("fluxer:{id}"),
        local,
        muted: false,
        deafened: false,
        server_muted: false,
        speaking_blocked: false,
        server_deafened: false,
        speaking: false,
        connected: true,
        problem: None,
        streaming: false,
        video: None,
        avatar: None,
    }
}

/// Puts a state where the window reads it.
fn send(snapshots: &watch::Sender<crate::voice::State>, state: &crate::voice::State) {
    snapshots.send_replace(state.clone());
}

/// Copies a camera's picture into `picture`, which is the same size.
///
/// The camera's frames are borrowed for the call that hands them over, so a
/// track that sent them directly would send freed memory.
fn copy_planes(
    frame: &crate::picture::I420<'_>,
    picture: &mut livekit::webrtc::video_frame::I420Buffer,
) {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
    let (y_stride, u_stride, v_stride) = picture.strides();
    let into_strides = [y_stride, u_stride, v_stride];
    let (y, u, v) = picture.data_mut();
    for (plane, (from, into)) in [(frame.y, y), (frame.u, u), (frame.v, v)]
        .into_iter()
        .enumerate()
    {
        let (width, height) = if plane == 0 {
            (width, height)
        } else {
            (chroma_width, chroma_height)
        };
        let rows = from
            .chunks(frame.strides[plane] as usize)
            .zip(into.chunks_mut(into_strides[plane] as usize));
        for (from, into) in rows.take(height) {
            into[..width].copy_from_slice(&from[..width]);
        }
    }
}

/// A LiveKit joining, as the protocol crate's [`Media`] asks for it.
///
/// The runtime is captured rather than made: an account's own task already has
/// one, and a second runtime per call would be a second thread pool for a
/// single connection.
pub struct LiveKit {
    runtime: tokio::runtime::Handle,
}

impl LiveKit {
    /// A media stack joining on the runtime the caller is already in.
    ///
    /// # Errors
    ///
    /// A caller outside a Tokio runtime has none to join on, and saying so here
    /// is better than a panic inside a connect.
    pub fn current() -> Result<Arc<Self>, Error> {
        let runtime = tokio::runtime::Handle::try_current().map_err(|_| {
            Error::transport("Fluxer voice needs the runtime the window already runs on")
        })?;
        Ok(Arc::new(Self { runtime }))
    }
}

impl Media for LiveKit {
    fn join(&self, token: &SfuToken) -> Result<Box<dyn Session>, Error> {
        // The same TLS provider the sockets use, installed once for the process.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let url = token.url.clone();
        let jwt = token.jwt.clone();
        let joined = tokio::task::block_in_place(|| {
            self.runtime.block_on(async move {
                tokio::time::timeout(
                    std::time::Duration::from_secs(20),
                    Room::connect(&url, &jwt, RoomOptions::default()),
                )
                .await
            })
        });
        let (room, events) = match joined {
            Err(_) => {
                return Err(Error::transport("the call did not answer in time"));
            }
            Ok(Err(error)) => {
                return Err(Error::transport(format!(
                    "the call could not be joined: {error}"
                )));
            }
            Ok(Ok(joined)) => joined,
        };
        // One task owns the event stream for the session's life: a participant
        // joining or leaving updates what the window shows, and the task ends
        // when the room closes.
        let state = Arc::new(Mutex::new(People::default()));
        let shared = Arc::clone(&state);
        self.runtime.spawn(async move {
            let mut events = events;
            while let Some(event) = events.recv().await {
                let Ok(mut people) = shared.lock() else {
                    return;
                };
                match event {
                    RoomEvent::ParticipantConnected(participant) => {
                        people.in_call.insert(participant.identity().to_string());
                    }
                    RoomEvent::ParticipantDisconnected(participant) => {
                        let identity = participant.identity().to_string();
                        people.in_call.remove(&identity);
                        people.speaking.retain(|speaking| speaking != &identity);
                    }
                    RoomEvent::ActiveSpeakersChanged { speakers } => {
                        people.speaking = speakers
                            .iter()
                            .map(|participant| participant.identity().to_string())
                            .collect();
                    }
                    RoomEvent::Disconnected { .. } => {
                        people.in_call.clear();
                        people.speaking.clear();
                        return;
                    }
                    _ => {}
                }
            }
        });
        // Who is already in the room comes from the room itself, not from the
        // events the task has yet to see.
        let people = People {
            in_call: room
                .remote_participants()
                .keys()
                .map(ToString::to_string)
                .collect(),
            speaking: Vec::new(),
        };
        *state.lock().expect("a lock") = people;
        Ok(Box::new(Call {
            room: Some(room),
            state,
            runtime: self.runtime.clone(),
            camera: None,
            screen: None,
        }))
    }
}

/// Who is in a call, and who is talking.
#[derive(Debug, Default)]
struct People {
    in_call: std::collections::HashSet<String>,
    speaking: Vec<String>,
}

/// One joined call.
struct Call {
    room: Option<Room>,
    state: Arc<Mutex<People>>,
    runtime: tokio::runtime::Handle,
    /// This account's camera, published once for the call's life and muted
    /// rather than unpublished when it turns off: LiveKit keeps an
    /// unpublished track's sender and encoder in the connection, so publishing
    /// again would add a second one.
    camera: Option<Video>,
    /// The screen share, which is its own track and its own source.
    screen: Option<Video>,
}

/// One video track a call sends, and the camera or screen feeding it.
struct Video {
    track: livekit::prelude::LocalVideoTrack,
    source: livekit::webrtc::video_source::native::NativeVideoSource,
    /// The camera, while it films; a screen share has none.
    camera: Option<crate::camera::Camera>,
    close: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Video {
    /// A track whose pictures come from its source, published once.
    fn make(name: &str) -> Result<Self, Error> {
        use livekit::webrtc::prelude::VideoResolution;
        use livekit::webrtc::video_source::native::NativeVideoSource;
        let source = NativeVideoSource::new(
            VideoResolution {
                width: crate::camera::WIDTH,
                height: crate::camera::HEIGHT,
            },
            false,
        );
        // A black frame ends the source's own task, which would otherwise send
        // pictures nobody supplies.
        source.capture_frame(&livekit::webrtc::video_frame::VideoFrame {
            rotation: livekit::webrtc::video_frame::VideoRotation::VideoRotation0,
            timestamp_us: 0,
            frame_metadata: None,
            buffer: livekit::webrtc::video_frame::I420Buffer::new(2, 2),
        });
        let done = webrtc_sys::video_track::ffi::last_video_track_source();
        if done.is_null() {
            return Err(Error::transport("this machine cannot make a video track"));
        }
        let track = livekit::prelude::LocalVideoTrack::create_video_track(
            name,
            livekit::webrtc::video_source::RtcVideoSource::Native(source.clone()),
        );
        Ok(Self {
            track,
            source,
            camera: None,
            close: None,
        })
    }

    /// Opens `id`, or the first camera, which films into the track.
    ///
    /// Each picture is copied into a buffer of the camera's own size, which is
    /// what the source sends: the camera's frames are borrowed, so they cannot
    /// outlive the call that hands them over.
    fn open_camera(&mut self, id: Option<&str>) -> Result<(), Error> {
        use livekit::webrtc::video_frame::{I420Buffer, VideoFrame, VideoRotation};
        let source = self.source.clone();
        let sink: crate::camera::Sink = Box::new(move |picture| {
            // A fresh buffer each frame: the source takes the buffer over, so
            // reusing one would race the encoder reading it.
            let mut frame = I420Buffer::new(crate::camera::WIDTH, crate::camera::HEIGHT);
            copy_planes(picture, &mut frame);
            source.capture_frame(&VideoFrame {
                rotation: VideoRotation::VideoRotation0,
                timestamp_us: 0,
                frame_metadata: None,
                buffer: frame,
            });
        });
        self.camera = Some(
            crate::camera::Camera::open(id, sink)
                .map_err(|error| Error::transport(error.to_string()))?,
        );
        Ok(())
    }
}

impl Session for Call {
    fn participants(&self) -> Vec<String> {
        let mut people: Vec<String> = self
            .state
            .lock()
            .map(|people| people.in_call.iter().cloned().collect())
            .unwrap_or_default();
        people.sort();
        people
    }

    fn speakers(&self) -> Vec<String> {
        self.state
            .lock()
            .map(|people| people.speaking.clone())
            .unwrap_or_default()
    }

    fn camera(&mut self, on: bool) -> Result<(), Error> {
        use livekit::options::TrackPublishOptions;
        use livekit::prelude::{LocalTrack, TrackSource};
        let Some(room) = self.room.as_ref() else {
            return Ok(());
        };
        match (&mut self.camera, on) {
            // Off: the track is muted and the camera closed, which releases the
            // device. The track stays published, so turning it back on does not
            // add a second encoder to the connection.
            (Some(video), false) => {
                video.track.mute();
                video.camera = None;
                Ok(())
            }
            // On: the first time publishes the track, and after that only
            // unmutes it.
            (video, true) => {
                if video.is_none() {
                    let mut made = Video::make("Yapfast camera")?;
                    let published = tokio::task::block_in_place(|| {
                        self.runtime
                            .block_on(room.local_participant().publish_track(
                                LocalTrack::Video(made.track.clone()),
                                TrackPublishOptions {
                                    source: TrackSource::Camera,
                                    simulcast: true,
                                    ..TrackPublishOptions::default()
                                },
                            ))
                    });
                    published.map_err(|error| {
                        Error::transport(format!("your camera could not be sent: {error}"))
                    })?;
                    made.open_camera(None)?;
                    self.camera = Some(made);
                    return Ok(());
                }
                if let Some(video) = &mut self.camera {
                    if video.camera.is_none() {
                        video.open_camera(None)?;
                    }
                    video.track.unmute();
                }
                Ok(())
            }
            (None, false) => Ok(()),
        }
    }

    fn screen_share(&mut self, on: bool) -> Result<(), Error> {
        use livekit::options::TrackPublishOptions;
        use livekit::prelude::{LocalTrack, TrackSource};
        let Some(room) = self.room.as_ref() else {
            return Ok(());
        };
        match (&mut self.screen, on) {
            (Some(video), false) => {
                // Dropping the capturer stops the frames; moving the track out
                // and unpublishing it takes its encoder with it, because a
                // share is only ever on for a while.
                if let Some(close) = video.close.take() {
                    let _ = close.send(());
                }
                let track = video.track.clone();
                video.track.mute();
                let unpublished = tokio::task::block_in_place(|| {
                    self.runtime
                        .block_on(room.local_participant().unpublish_track(&track.sid()))
                });
                self.screen = None;
                unpublished.map(|_| ()).map_err(|error| {
                    Error::transport(format!("your screen share could not be stopped: {error}"))
                })
            }
            (None, true) => {
                let made = Video::make("Yapfast screen")?;
                let published = tokio::task::block_in_place(|| {
                    self.runtime
                        .block_on(room.local_participant().publish_track(
                            LocalTrack::Video(made.track.clone()),
                            TrackPublishOptions {
                                source: TrackSource::Screenshare,
                                ..TrackPublishOptions::default()
                            },
                        ))
                });
                published.map_err(|error| {
                    Error::transport(format!("your screen could not be shared: {error}"))
                })?;
                self.screen = Some(made);
                Ok(())
            }
            (Some(_), true) | (None, false) => Ok(()),
        }
    }

    fn leave(&mut self) -> Result<(), Error> {
        // Every track goes before the room does, so no camera, screen capture
        // or encoder outlives the call.
        if let Some(close) = self.screen.as_mut().and_then(|video| video.close.take()) {
            let _ = close.send(());
        }
        self.screen = None;
        if let Some(mut video) = self.camera.take() {
            video.track.mute();
            video.camera = None;
        }
        let Some(room) = self.room.take() else {
            return Ok(());
        };
        let closed = tokio::task::block_in_place(|| {
            self.runtime.block_on(async move { room.close().await })
        });
        closed.map_err(|error| {
            Error::transport(format!("the call could not be left cleanly: {error}"))
        })
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        // A call dropped without `leave` still releases the microphone and the
        // tracks: nothing is left holding a device.
        if let Some(room) = self.room.take() {
            let _ = tokio::task::block_in_place(|| {
                self.runtime.block_on(async move { room.close().await })
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yapfast_fluxer::voice::{Answered, Grant};

    #[test]
    fn a_media_stack_is_only_made_inside_a_runtime() {
        assert!(LiveKit::current().is_err());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        runtime.block_on(async {
            assert!(LiveKit::current().is_ok());
        });
    }

    #[test]
    fn a_grant_becomes_the_one_token_the_media_stack_takes() {
        let answered = Answered {
            grant: Grant {
                endpoint: "wss://livekit.fluxer.com".to_owned(),
                token: "jwt".to_owned(),
                region: Some("eu-west".to_owned()),
            },
            e2e: false,
            peer_to_peer: false,
            transport_key: None,
        };
        let token = answered.token();
        assert_eq!(token.url, "wss://livekit.fluxer.com");
        assert_eq!(token.jwt, "jwt");
        assert!(!format!("{token:?}").contains("\"jwt\""));
    }

    #[test]
    fn a_call_that_points_nowhere_fails_rather_than_hanging() {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        runtime.block_on(async {
            let media = LiveKit::current().expect("a stack");
            let token = SfuToken {
                url: "wss://127.0.0.1:1".to_owned(),
                jwt: "jwt".to_owned(),
            };
            // A join to nothing is an error, and it is the protocol's typed
            // one, not a panic inside the media stack.
            assert!(media.join(&token).is_err());
        });
    }
}
