//! Discord's Spotify auto-pause (its SpotifyStore, module 655116):
//! talking in a voice call on this client while this account's Spotify
//! plays for 30 seconds pauses Spotify through its Web API (`PUT
//! /me/player/pause`), and Discord shows "Spotify playback paused while
//! transmitting audio." Nothing resumes it. A pause in the talking longer
//! than 100 ms starts the 30 seconds over.
//!
//! Discord also pauses it every 30 seconds while a Go Live shares the
//! Spotify window with its sound; Yapfast's share picker doesn't know which
//! app a window is (the desktop portal doesn't say), so that half isn't
//! here.
//!
//! A plugin's `no_auto_pause` override is Vencord SpotifyCrack's patch,
//! which makes the pausing function return at once: no pause, no notice.

use std::{sync::Arc, time::Duration};

use tokio::{sync::watch, time::Instant};

use crate::spotify::{Command, Control, Overrides, Own};

/// How long talking over Spotify lasts before it's paused (`U`).
pub const TALKING: Duration = Duration::from_secs(30);
/// How long a break in the talking may be before the wait starts over
/// (the store's 100 ms timer).
pub const BREAK: Duration = Duration::from_millis(100);

/// Starts the watch: `transmitting` is whether this account talks in a call
/// on this client now. Returns a count of the pauses made, for the notice.
pub(crate) fn start(
    control: Arc<Control>,
    transmitting: watch::Receiver<bool>,
    own: watch::Receiver<Own>,
    overrides: watch::Receiver<Overrides>,
) -> watch::Receiver<u64> {
    start_with(control, transmitting, own, overrides, (TALKING, BREAK))
}

pub(crate) fn start_with(
    control: Arc<Control>,
    mut transmitting: watch::Receiver<bool>,
    mut own: watch::Receiver<Own>,
    overrides: watch::Receiver<Overrides>,
    (talking, gap): (Duration, Duration),
) -> watch::Receiver<u64> {
    let (paused, paused_seen) = watch::channel(0);
    tokio::spawn(async move {
        let far = Duration::from_secs(60 * 60 * 24 * 365);
        // The store's two timers: `V`, the pause, and `H`, which calls it off.
        let mut pause_at: Option<Instant> = None;
        let mut call_off_at: Option<Instant> = None;
        loop {
            let talking_now = *transmitting.borrow_and_update();
            let playing = own.borrow_and_update().playing.is_some();
            if talking_now && playing {
                pause_at.get_or_insert_with(|| Instant::now() + talking);
                call_off_at = None;
            } else {
                call_off_at.get_or_insert_with(|| Instant::now() + gap);
            }
            let pause_due = pause_at.unwrap_or_else(|| Instant::now() + far);
            let call_off_due = call_off_at.unwrap_or_else(|| Instant::now() + far);
            tokio::select! {
                () = paused.closed() => return,
                changed = transmitting.changed() => if changed.is_err() { return },
                changed = own.changed() => if changed.is_err() { return },
                () = tokio::time::sleep_until(call_off_due), if call_off_at.is_some() => {
                    call_off_at = None;
                    pause_at = None;
                }
                () = tokio::time::sleep_until(pause_due), if pause_at.is_some() => {
                    pause_at = None;
                    let own = own.borrow().clone();
                    // `eo`: only while something plays, on an active device.
                    if overrides.borrow().no_auto_pause
                        || own.playing.is_none()
                        || own.device.is_none()
                    {
                        continue;
                    }
                    paused.send_modify(|count| *count += 1);
                    tracing::info!("Playback auto paused");
                    let control = control.clone();
                    tokio::spawn(async move {
                        if let Err(refusal) = control.run(&Command::Pause).await {
                            tracing::warn!(%refusal, "Spotify didn't pause");
                        }
                    });
                }
            }
        }
    });
    paused_seen
}

#[cfg(test)]
mod tests {
    use tokio::time::timeout;

    use super::*;
    use crate::listen_along::tests::{control, spotify};

    const WAITS: (Duration, Duration) = (Duration::from_millis(300), Duration::from_millis(50));

    fn playing(on: bool) -> Own {
        Own {
            linked: true,
            device: Some("dev1".into()),
            state: None,
            playing: on.then(|| ("song".to_owned(), false)),
        }
    }

    #[tokio::test]
    async fn talking_over_spotify_pauses_it_unless_a_plugin_says_not() {
        let (base, mut taken) = spotify("premium", 204, "").await;
        let (talk, talk_rx) = watch::channel(false);
        let (_own, own_rx) = watch::channel(playing(true));
        let (overrides_tx, overrides) = watch::channel(Overrides::default());
        let mut paused = start_with(control(base), talk_rx, own_rx, overrides, WAITS);

        // Talking with short breaks for the whole wait: paused once.
        talk.send_replace(true);
        tokio::time::sleep(Duration::from_millis(100)).await;
        talk.send_replace(false);
        talk.send_replace(true);
        timeout(Duration::from_secs(5), paused.changed())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(*paused.borrow_and_update(), 1);
        let (method, path, _) = timeout(Duration::from_secs(5), taken.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            (method.as_str(), path.as_str()),
            ("PUT", "/me/player/pause")
        );

        // A break longer than 100 ms starts the wait over.
        talk.send_replace(false);
        tokio::time::sleep(Duration::from_millis(150)).await;
        talk.send_replace(true);
        tokio::time::sleep(Duration::from_millis(200)).await;
        talk.send_replace(false);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(!paused.has_changed().unwrap());

        // SpotifyCrack's override: the wait runs out, nothing happens.
        overrides_tx.send_replace(Overrides {
            no_auto_pause: true,
            ..Overrides::default()
        });
        talk.send_replace(true);
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(!paused.has_changed().unwrap());
        assert!(taken.try_recv().is_err());
    }

    #[tokio::test]
    async fn talking_with_nothing_playing_pauses_nothing() {
        let (base, mut taken) = spotify("premium", 204, "").await;
        let (_talk, talk_rx) = watch::channel(true);
        let (_own, own_rx) = watch::channel(playing(false));
        let (_overrides, overrides) = watch::channel(Overrides::default());
        let paused = start_with(control(base), talk_rx, own_rx, overrides, WAITS);
        tokio::time::sleep(Duration::from_millis(600)).await;
        assert!(!paused.has_changed().unwrap());
        assert!(taken.try_recv().is_err());
    }
}
