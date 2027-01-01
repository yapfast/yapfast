//! Yapfast's application state and native network services, independent of the UI.
//! Matrix and Discord are the `matrix` and `discord` Cargo features.
// Matrix sync's encrypted-event futures exceed rustc's default trait depth.
#![recursion_limit = "256"]
// A build without networks only runs the preview and device checks.
#![cfg_attr(not(any(feature = "matrix", feature = "discord")), allow(dead_code))]

use anyhow::Context;
/// The Discord protocol, for clients that hand the application Discord's
/// state themselves, as the UI's tests do.
#[cfg(feature = "discord")]
pub use yapfast_discord;

pub mod application;
mod audio_io;
pub use audio_io::{set_windows_effects, silence_audio};
pub mod backend;
pub mod blocks;
pub mod call_details;
#[cfg(feature = "matrix")]
pub mod calls;
pub mod camera;
#[cfg(feature = "discord")]
mod certified;
pub mod chat;
pub mod cli;
#[cfg(feature = "discord")]
pub mod client_sounds;
#[cfg(feature = "discord")]
pub mod clip;
pub mod clock;
pub mod clock_format;
#[cfg(feature = "deep-filter")]
mod declick;
#[cfg(feature = "discord")]
pub mod decode;
#[cfg(feature = "discord")]
mod dereverb;
pub mod discord;
#[cfg(feature = "discord")]
pub mod discord_audio;
#[cfg(feature = "discord")]
pub mod discord_link;
#[cfg(feature = "discord")]
pub mod discord_network;
#[cfg(feature = "discord")]
mod discord_rpc;
#[cfg(feature = "discord")]
pub mod discord_text;
#[cfg(feature = "discord")]
mod discord_video;
#[cfg(feature = "discord")]
mod discord_voice;
pub mod dominant_colour;
pub mod emoji;
#[cfg(feature = "discord")]
pub mod encode;
#[cfg(feature = "matrix")]
pub mod experiment;
pub mod frames;
pub mod i18n;
pub mod keybinds;
pub mod layout_file;
pub mod leveling;
pub mod links;
pub mod logging;
#[cfg(feature = "discord")]
mod lottie;
#[cfg(feature = "matrix")]
mod matrix_chat;
#[cfg(feature = "matrix")]
mod matrix_media;
#[cfg(feature = "matrix")]
mod matrix_video;
#[cfg(feature = "matrix")]
mod matrix_voice;
pub mod mention;
pub mod meter;
pub mod network;
pub mod new_tags;
pub mod noise;
pub mod picture;
#[cfg(feature = "discord")]
pub mod playback;
#[cfg(feature = "plugins")]
pub mod plugins;
pub mod push_to_talk;
#[cfg(feature = "discord")]
pub mod ring;
pub mod runtime;
pub mod search_words;
#[cfg(feature = "matrix")]
pub mod session;
#[cfg(feature = "discord")]
pub mod soundboard;
pub mod sounds;
pub mod spoiler;
pub mod startup;
#[cfg(feature = "discord")]
pub mod stream_audio;
#[cfg(feature = "discord")]
pub mod stream_worker;
pub mod theme;
#[cfg(feature = "plugins")]
pub use yapfast_plugins::tweaks;

pub mod themes;
#[cfg(feature = "discord")]
pub mod video;
#[cfg(feature = "discord")]
pub mod video_player;
pub mod voice;
#[cfg(feature = "matrix")]
pub mod voice_demo;
#[cfg(feature = "discord")]
mod voice_message;
pub mod voice_modules;
#[cfg(feature = "discord")]
pub(crate) mod voice_recorder;
pub mod voice_roster;
pub mod voice_settings;
pub mod volume;
pub mod zoom;

/// Install the TLS provider before starting Matrix or calling services.
pub fn init_tls() -> anyhow::Result<()> {
    rustls::crypto::aws_lc_rs::default_provider()
        .install_default()
        .map_err(|_| anyhow::anyhow!("could not initialize the TLS provider"))
}

/// Where Yapfast keeps its sessions and local settings unless given --data-dir.
///
/// A file named `portable.txt` beside the executable makes the copy portable:
/// its data goes in `data` beside the executable instead of the platform's
/// application-data folder.
pub fn default_directory() -> anyhow::Result<std::path::PathBuf> {
    if let Some(found) = portable_directory(std::env::current_exe().ok().as_deref(), |path| {
        path.is_file()
    }) {
        return Ok(found);
    }
    directories::ProjectDirs::from("io.github", "yapfast", "Yapfast")
        .map(|dirs| dirs.data_local_dir().to_owned())
        .context("could not find an application data directory; pass --data-dir")
}

/// The file beside the executable that makes a copy of Yapfast portable.
const PORTABLE_MARKER: &str = "portable.txt";

/// The data folder `executable`'s copy uses while `portable.txt` sits beside
/// it: `data` in the executable's folder.
fn portable_directory(
    executable: Option<&std::path::Path>,
    exists: impl Fn(&std::path::Path) -> bool,
) -> Option<std::path::PathBuf> {
    let folder = executable?.parent()?;
    exists(&folder.join(PORTABLE_MARKER)).then(|| folder.join("data"))
}

/// The person's Pictures folder, as the desktop names it: the XDG user
/// directory on Linux, and the known folder on Windows and macOS, which
/// follows a Pictures folder moved to OneDrive.
pub fn pictures_directory() -> Option<std::path::PathBuf> {
    directories::UserDirs::new()?
        .picture_dir()
        .map(std::path::Path::to_path_buf)
}

/// Keeps the cookies Discord sets, and the account as last seen, in `root`
/// across restarts. A missing `root` is made readable only by its owner
/// first, as the Matrix session store asks of it; the caches' folders
/// would otherwise make it with the default permissions.
#[cfg(feature = "discord")]
pub fn keep_discord_files(root: &std::path::Path) {
    let mut folder = std::fs::DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    if let Err(error) = folder.create(root) {
        tracing::warn!(%error, "could not create the data folder");
    }
    yapfast_discord::cookies::keep_in(root.join("discord-cookies.json"));
    yapfast_discord::cache::keep_in(root.join("discord-account.json"));
}

/// Check linked native services without a session, network request or audio device.
pub async fn check_build() {
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    #[cfg(target_os = "macos")]
    {
        // The factory enumerates the Objective-C video codecs before any
        // call connects. Missing categories would abort at that point.
        let factory = webrtc_sys::peer_connection_factory::ffi::create_peer_connection_factory();
        assert!(!factory.is_null(), "WebRTC peer connection factory");
    }
    #[cfg(feature = "matrix")]
    {
        calls::check_native_build();
        let _ = matrix_sdk::Client::builder();
    }
    #[cfg(feature = "discord")]
    {
        let _ = yapfast_discord::voice::live_microphone();
        check_opus();
    }
}

/// Encodes a tone with Opus and decodes it again. Discord calls' Opus is the
/// libopus inside libwebrtc's archive, called directly, so this checks it
/// links and works on each platform.
#[cfg(feature = "discord")]
fn check_opus() {
    const RATE: u32 = 48_000;
    const FRAME: usize = RATE as usize / 50;
    let tone: Vec<f32> = (0..FRAME)
        .flat_map(|at| {
            let sample = 0.5 * (at as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin();
            [sample, sample]
        })
        .collect();
    let mut encoder =
        yapfast_discord::opus::Encoder::new(2, yapfast_discord::opus::Application::Audio, 128_000)
            .expect("an Opus encoder");
    let mut decoder = yapfast_discord::opus::Decoder::new(2).expect("an Opus decoder");
    let mut packet = [0u8; 4000];
    let mut decoded = vec![0i16; FRAME * 2];
    // The first frames are mostly the encoder's lookahead.
    for _ in 0..5 {
        let size = encoder
            .encode_float(&tone, &mut packet)
            .expect("Opus encodes");
        let frames = decoder
            .decode(&packet[..size], &mut decoded, false)
            .expect("Opus decodes");
        assert_eq!(frames, FRAME, "Opus decoded the wrong length");
    }
    let peak = decoded.iter().fold(0f32, |peak, &sample| {
        peak.max(f32::from(sample).abs() / 32_768.0)
    });
    assert!(peak > 0.3, "Opus lost the tone: its peak is {peak}");
}

/// Cargo runs library tests from the crate directory; retain workspace-local fixtures.
#[cfg(all(test, feature = "matrix"))]
fn test_data_directory() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(".local")
}

#[cfg(test)]
mod portable_tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_portable_marker_beside_the_executable_keeps_data_there() {
        let exe = Path::new("/opt/yapfast/yapfast");
        let marker = PathBuf::from("/opt/yapfast/portable.txt");
        assert_eq!(
            portable_directory(Some(exe), |path| path == marker),
            Some(PathBuf::from("/opt/yapfast/data"))
        );
        assert_eq!(portable_directory(Some(exe), |_| false), None);
        assert_eq!(
            portable_directory(None, |_| true),
            None,
            "without an executable there is no folder to keep the marker in"
        );
    }
}
