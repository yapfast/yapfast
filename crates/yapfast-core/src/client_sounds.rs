//! Discord's own sounds, for Settings → Sounds → Discord's sounds: which of
//! its web client's files each of Yapfast's sounds and call tones is, and
//! downloading them. Yapfast ships none of them. They come from Discord's own
//! site, on this device, once the person asks.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use tokio::task::JoinSet;
use yapfast_discord::api::Api;

use crate::themes::media::{SoundSlot, seconds};

/// Each slot's sound, as Discord's client names it, and its file under
/// `https://discord.com/assets/`, named by a hash of what's in it: it only
/// changes when Discord changes the sound. The web bundle has them as
/// `"./user_join.mp3"`. Mentions play the message sound, as there; its
/// `mention1` isn't used.
pub const SOUNDS: [(SoundSlot, &str, &str); 22] = [
    (SoundSlot::Join, "user_join", "b135ff6c8e091b43"),
    (SoundSlot::Leave, "user_leave", "7b9a183742515fc2"),
    (SoundSlot::Disconnect, "disconnect", "dd0911025fe00b2e"),
    (SoundSlot::Moved, "user_moved", "4003230e4086b680"),
    (SoundSlot::Mute, "mute", "2d3b4ba32c34c862"),
    (SoundSlot::Unmute, "unmute", "e74c4a06134a20e4"),
    (SoundSlot::Deafen, "deafen", "529ff198eac567af"),
    (SoundSlot::Undeafen, "undeafen", "b150f03c89944403"),
    (SoundSlot::CameraOn, "camera_on", "855607d0932ea396"),
    (SoundSlot::CameraOff, "camera_off", "b1dd204729fe78b4"),
    (SoundSlot::Message, "message1", "3ed22d14f3c30bc4"),
    (SoundSlot::CurrentChannel, "message3", "4f53c2f31ea0cdd8"),
    (SoundSlot::Mention, "message1", "3ed22d14f3c30bc4"),
    (
        SoundSlot::ViewerJoin,
        "stream_user_joined",
        "3d2af2764581bb2e",
    ),
    (
        SoundSlot::ViewerLeave,
        "stream_user_left",
        "24ae9dc0184bd570",
    ),
    (SoundSlot::StreamStart, "stream_started", "abe52a3c92953edb"),
    (SoundSlot::StreamStop, "stream_ended", "cbff07b5a83e0321"),
    (
        SoundSlot::ActivityStart,
        "activity_launch",
        "a71f183dc4de32a3",
    ),
    (SoundSlot::PttActivate, "ptt_start", "f5c8ec31889c5317"),
    (SoundSlot::PttDeactivate, "ptt_stop", "34b5969be3a063ba"),
    (SoundSlot::Ring, "call_ringing", "c2a7111bb44b8da0"),
    (SoundSlot::Ringback, "call_calling", "5146737af413d88e"),
];

/// How loud Discord's client plays its sounds, and its ringing, against the
/// files.
const EVENT_VOLUME: f32 = 0.4;
const RING_VOLUME: f32 = 1.0;

/// Where Yapfast's own sounds peak, so that twice the volume still fits.
const EVENT_PEAK: f32 = 0.25;

/// The largest file taken; the largest there is is 128 KiB.
const MOST_BYTES: usize = 1 << 20;

/// Downloads them all, each as 48 kHz interleaved stereo as loud as Discord's
/// client plays it. One that doesn't come, or doesn't play, fails them all.
pub async fn download() -> Result<Vec<(SoundSlot, Vec<i16>)>> {
    let api = Arc::new(Api::anonymous()?);
    let mut downloads = JoinSet::new();
    for (slot, name, file) in SOUNDS {
        let api = api.clone();
        downloads.spawn(async move {
            let data = api
                .web_asset(&format!("{file}.mp3"), MOST_BYTES)
                .await
                .with_context(|| format!("could not download {name}"))?;
            let samples = tokio::task::spawn_blocking(move || decode(slot, &data))
                .await?
                .with_context(|| format!("could not read {name}"))?;
            anyhow::Ok((slot, samples))
        });
    }
    let mut sounds = Vec::with_capacity(SOUNDS.len());
    while let Some(sound) = downloads.join_next().await {
        sounds.push(sound??);
    }
    Ok(sounds)
}

fn decode(slot: SoundSlot, data: &[u8]) -> Result<Vec<i16>> {
    let mut samples = crate::soundboard::decode(data)?;
    ensure!(seconds(&samples) <= slot.longest(), "it is too long");
    let peak = samples
        .iter()
        .map(|sample| sample.unsigned_abs())
        .max()
        .unwrap_or(0);
    let gain = if matches!(slot, SoundSlot::Ring | SoundSlot::Ringback) {
        RING_VOLUME
    } else {
        let peak = f32::from(peak.max(1)) / f32::from(i16::MAX);
        EVENT_VOLUME.min(EVENT_PEAK / peak)
    };
    for sample in &mut samples {
        *sample = (f32::from(*sample) * gain) as i16;
    }
    Ok(samples)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ring::Tone, sounds::Sound};

    #[test]
    fn every_sound_and_tone_has_discords() {
        let slots: std::collections::BTreeSet<_> = SOUNDS.iter().map(|sound| sound.0).collect();
        assert_eq!(slots.len(), SOUNDS.len());
        for sound in Sound::ALL {
            assert!(slots.contains(&SoundSlot::of_sound(sound)), "{sound:?}");
        }
        assert!(slots.contains(&SoundSlot::Ring) && slots.contains(&SoundSlot::Ringback));
        assert_eq!(slots.len(), Sound::ALL.len() + Tone::ALL.len());
    }

    #[test]
    fn events_leave_room_for_twice_the_volume() {
        let tone = include_bytes!("../../../testing/fixtures/soundboard-tone.mp3");
        let peak = |slot| {
            let samples = decode(slot, tone).unwrap();
            samples.iter().map(|s| s.unsigned_abs()).max().unwrap()
        };
        let most = (EVENT_PEAK * f32::from(i16::MAX)) as u16 + 1;
        assert!(peak(SoundSlot::Message) <= most);
        assert!(peak(SoundSlot::Message) < peak(SoundSlot::Ring));
        assert!(decode(SoundSlot::Message, b"<!doctype html>").is_err());
    }
}
