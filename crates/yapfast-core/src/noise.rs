//! Noise suppression for Discord voice's microphone, and the voice gate's
//! sensitivity. DeepFilterNet 3 takes out noise by default, keyboard clicks
//! included; RNNoise stays available to compare. Both work on 10 ms blocks at
//! 48 kHz, as the microphone does, two at a time: a call sends 20 ms. A quiet
//! microphone is lifted for DeepFilterNet, which hears speech best at a usual
//! level, and comes out at the level it had.
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};

use serde::{Deserialize, Serialize};

/// Which network takes out the microphone's noise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Suppressor {
    #[default]
    DeepFilterNet,
    RNNoise,
    /// Leaves the noise in; RNNoise still tells the gate which blocks are
    /// speech.
    Off,
}

impl Suppressor {
    /// Keep the saved preference intact when this build has only RNNoise.
    pub const fn effective(self) -> Self {
        match self {
            Self::DeepFilterNet if !cfg!(feature = "deep-filter") => Self::RNNoise,
            other => other,
        }
    }

    pub const fn choices() -> &'static [Self] {
        if cfg!(feature = "deep-filter") {
            &[Self::DeepFilterNet, Self::RNNoise, Self::Off]
        } else {
            &[Self::RNNoise, Self::Off]
        }
    }
}

/// How far the suppressor turns noise down. Less leaves some of the room in,
/// which can sound more natural. Below 20 dB, DeepFilterNet's leftover typing
/// got past the voice gate's level: at 12 dB the gate sent 81-86% of pauses
/// with typing, rather than 6.4% at full strength.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Strength {
    /// Takes out all the noise it can, and with it high-pitched giggles and
    /// breathy laughs, which DeepFilterNet takes for noise.
    Full,
    /// Sends about half of such a laugh, and as little typing in pauses as
    /// Full does.
    #[default]
    Medium,
    Light,
}

impl Strength {
    /// The attenuation limit, in dB.
    const fn limit(self) -> f32 {
        match self {
            Strength::Full => FULL,
            Strength::Medium => 30.0,
            Strength::Light => 20.0,
        }
    }
}

/// An attenuation limit of this many dB or more takes out all the noise the
/// network can.
const FULL: f32 = 100.0;

/// The quietest speech the voice gate sends unless changed, in RMS dBFS after
/// processing.
pub const DEFAULT_SENSITIVITY: f32 = -60.0;

static SUPPRESSOR: AtomicU8 = AtomicU8::new(0);
static LIMIT: AtomicU32 = AtomicU32::new(Strength::Medium.limit().to_bits());
static SENSITIVITY: AtomicU32 = AtomicU32::new(DEFAULT_SENSITIVITY.to_bits());
static DEREVERB: AtomicBool = AtomicBool::new(false);
static DECLICK: AtomicBool = AtomicBool::new(true);
static LIFTING: AtomicBool = AtomicBool::new(true);
static LIFT: AtomicU32 = AtomicU32::new(0);

/// Chooses the suppressor for every call; a call going on switches at its
/// next block.
pub fn set(suppressor: Suppressor) {
    SUPPRESSOR.store(suppressor as u8, Ordering::Relaxed);
    crate::voice_settings::changed();
}

pub fn chosen() -> Suppressor {
    saved().effective()
}

/// The suppressor chosen, also if this build doesn't have it.
pub(crate) fn saved() -> Suppressor {
    match SUPPRESSOR.load(Ordering::Relaxed) {
        1 => Suppressor::RNNoise,
        2 => Suppressor::Off,
        _ => Suppressor::DeepFilterNet,
    }
}

/// Sets how far every call's suppressor turns noise down; a call going on
/// takes it at its next block.
pub fn set_strength(strength: Strength) {
    set_limit(strength.limit());
}

/// Limits how far the suppressor turns noise down, in dB, by mixing some of
/// the microphone back in.
pub(crate) fn set_limit(decibels: f32) {
    LIMIT.store(decibels.to_bits(), Ordering::Relaxed);
}

#[cfg(feature = "discord")]
pub(crate) fn limit() -> f32 {
    f32::from_bits(LIMIT.load(Ordering::Relaxed))
}

/// Sets the quietest speech the voice gate sends in every call, in RMS dBFS
/// after processing; a call going on takes it at its next block.
pub fn set_sensitivity(decibels: f32) {
    SENSITIVITY.store(decibels.to_bits(), Ordering::Relaxed);
    crate::voice_settings::changed();
}

#[cfg(feature = "discord")]
pub(crate) fn sensitivity() -> f32 {
    f32::from_bits(SENSITIVITY.load(Ordering::Relaxed))
}

/// Takes a room's late reverb out of every call's microphone, before the
/// noise; a call going on takes it at its next block.
pub fn set_dereverb(on: bool) {
    DEREVERB.store(on, Ordering::Relaxed);
}

#[cfg(feature = "discord")]
pub(crate) fn dereverb() -> bool {
    DEREVERB.load(Ordering::Relaxed)
}

/// Takes what DeepFilterNet leaves of clicks out of every call's microphone,
/// as the declicker does; on unless this says otherwise. A call going on
/// takes it at its next block.
pub fn set_declick(on: bool) {
    DECLICK.store(on, Ordering::Relaxed);
}

#[cfg(feature = "deep-filter")]
pub(crate) fn declick() -> bool {
    DECLICK.load(Ordering::Relaxed)
}

/// Lifts a quiet microphone to the level DeepFilterNet hears speech best at,
/// before the network, and lowers its output as much; on unless this says
/// otherwise. A call going on lets its lift go, 10 dB a second.
pub fn set_lifting(on: bool) {
    LIFTING.store(on, Ordering::Relaxed);
}

#[cfg(feature = "deep-filter")]
pub(crate) fn lifting() -> bool {
    LIFTING.load(Ordering::Relaxed)
}

/// The lift a call's microphone last had, in dB: 0 for a microphone that's
/// loud enough. The next call starts from it.
pub fn lift() -> f32 {
    f32::from_bits(LIFT.load(Ordering::Relaxed))
}

/// Sets the lift the next call's microphone starts from, in dB; a call going
/// on keeps its own.
pub fn set_lift(decibels: f32) {
    let decibels = if decibels.is_finite() { decibels } else { 0.0 };
    LIFT.store(decibels.max(0.0).to_bits(), Ordering::Relaxed);
}

#[cfg(feature = "discord")]
pub(crate) use denoise::{BLOCK, Denoiser, PAIR, Sent};

#[cfg(feature = "discord")]
mod denoise {
    #[cfg(feature = "deep-filter")]
    use df::tract::{DfParams, DfTract, RuntimeParams};
    #[cfg(feature = "deep-filter")]
    use ndarray::{ArrayView2, ArrayViewMut2};

    use super::Suppressor;

    /// 10 ms at 48 kHz: both networks' frame.
    pub(crate) const BLOCK: usize = 480;
    const _: () = assert!(BLOCK == nnnoiseless::DenoiseState::FRAME_SIZE);
    /// Blocks the denoiser takes at once: a call's 20 ms frame. DeepFilterNet
    /// runs its networks once for both, which took its time per 10 ms from
    /// 188 us to 143 us. A call sends only whole frames, so the first block
    /// waited for the second anyway.
    pub(crate) const PAIR: usize = 2;

    /// Samples come in 16-bit range, as WebRTC processes them; DeepFilterNet
    /// works in full scale.
    #[cfg(feature = "deep-filter")]
    const FULL_SCALE: f32 = 32768.0;

    /// DeepFilterNet's estimate of a block's speech-to-noise ratio, in dB,
    /// from which the block counts as speech. It runs from -15 for silence to
    /// 35. Lower, keyboards opened the gate in pauses; higher, quiet speech
    /// sometimes didn't.
    #[cfg(feature = "deep-filter")]
    const SPEECH_SNR: f32 = 5.0;
    /// DeepFilterNet's speech-to-noise estimate below which a block is only
    /// noise, in dB, and how many such blocks in a row make a pause. In a
    /// pause, while the voice gate decides what's sent, its two decoders, two
    /// thirds of its work, don't run and the block's gains are zero, until a
    /// block isn't noise. 500 ms is past the
    /// voice gate's hold, so what the gate sends after speech is processed in
    /// full. Skipping them from the first such block took the wideband PESQ
    /// of what the gate sent over hiss from 3.00 to 2.62.
    #[cfg(feature = "deep-filter")]
    const NOISE_ONLY: f32 = -10.0;
    #[cfg(feature = "deep-filter")]
    const PAUSE: u32 = 50;
    /// The highest speech-to-noise estimate, in dB, at which DeepFilterNet
    /// still runs both its stages, the top of its range.
    #[cfg(feature = "deep-filter")]
    const GAINS_UP_TO: f32 = 35.0;
    /// RNNoise's probability from which a block counts as speech.
    const SPEECH_PROBABILITY: f32 = 0.6;

    /// Where the lift puts the loudest tenth of the blocks DeepFilterNet
    /// takes for speech, in RMS dBFS. Over the comparison's mixes, whose
    /// speech is at -26 dBFS, that tenth starts between -21 and -19, whatever
    /// the noise; the mean of the same blocks runs from -26 to -23 and their
    /// median from -33 to -25.
    #[cfg(feature = "deep-filter")]
    const LIFT_TO: f32 = -20.0;
    /// The most a microphone is lifted, in dB. DeepFilterNet takes no block
    /// for speech once speech is at -50 dBFS over typing, so nothing tells a
    /// quieter microphone's level.
    #[cfg(feature = "deep-filter")]
    const MOST_LIFT: f32 = 24.0;
    /// The least: a microphone that wants less stays as it is, to the bit.
    #[cfg(feature = "deep-filter")]
    const LEAST_LIFT: f32 = 3.0;
    /// How far the lift moves in a block at most, in dB: 10 dB a second.
    /// Swinging between 0 and 14 dB at 48 dB a second cost no PESQ against
    /// a lift halfway.
    #[cfg(feature = "deep-filter")]
    const LIFT_STEP: f32 = 0.1;
    /// The blocks of speech the lift goes by, the last 5 s of them, and how
    /// many it waits for before it leaves the lift it started from.
    #[cfg(feature = "deep-filter")]
    const LIFT_OVER: usize = 500;
    #[cfg(feature = "deep-filter")]
    const LIFT_AFTER: usize = 100;
    /// A block quieter than this isn't speech to go by, in RMS dBFS: libDF's
    /// own digital silence.
    #[cfg(feature = "deep-filter")]
    const LIFT_FLOOR: f32 = -70.0;

    /// Blocks inside DeepFilterNet: those that have gone in and not come
    /// out.
    #[cfg(feature = "deep-filter")]
    const INSIDE: usize = DEEP_FILTER_NET_LAG / BLOCK;

    /// Brings a quiet microphone up to the level DeepFilterNet hears speech
    /// best at, on its way into the network, and back down on its way out,
    /// so what follows gets the level the microphone had. DeepFilterNet
    /// depends on the level itself, not only on how far speech is above the
    /// noise: with speech at -40 dBFS it took the first words after 3 s or
    /// more of noise for noise, 662 ms late on average over 384 mixes, and
    /// 44 ms with all of it 14 dB louder; with speech at -50 dBFS over typing
    /// it turned the speech down 30 dB. From -32 to -26 dBFS it does best.
    /// Louder it loses a little, 2 dB of the speech over typing from -14
    /// dBFS up, so a loud microphone stays as it is.
    #[cfg(feature = "deep-filter")]
    struct Lift {
        /// The levels of the last blocks taken for speech, in RMS dBFS, and
        /// where the next goes once there are [`LIFT_OVER`].
        levels: Vec<f32>,
        next: usize,
        scratch: Vec<f32>,
        /// The lift the levels ask for, in dB: the one it started from until
        /// there are [`LIFT_AFTER`] of them.
        wanted: f32,
        /// The lift at the end of the last block in, in dB and as a gain.
        decibels: f32,
        gain: f32,
        /// The gain at the start and end of each block inside the network,
        /// oldest first, then of the pair going in.
        inside: [[f32; 2]; INSIDE + PAIR],
    }

    #[cfg(feature = "deep-filter")]
    impl Lift {
        /// Starts from a lift in dB, as the last call's microphone had.
        fn new(decibels: f32) -> Self {
            let decibels = decibels.clamp(0.0, MOST_LIFT);
            let gain = 10f32.powf(decibels / 20.0);
            Self {
                levels: Vec::new(),
                next: 0,
                scratch: Vec::new(),
                wanted: decibels,
                decibels,
                gain,
                inside: [[gain; 2]; INSIDE + PAIR],
            }
        }

        /// Raises a pair in full scale on its way into the network, moving
        /// toward the lift wanted, and returns each block's level before.
        fn raise(&mut self, pair: &mut [f32]) -> [f32; PAIR] {
            let wanted = if super::lifting() { self.wanted } else { 0.0 };
            let mut levels = [f32::NEG_INFINITY; PAIR];
            let entering = &mut self.inside[INSIDE..];
            let blocks = pair.as_chunks_mut::<BLOCK>().0;
            for ((block, level), gains) in blocks.iter_mut().zip(&mut levels).zip(entering) {
                let power = block.iter().map(|sample| sample * sample).sum::<f32>() / BLOCK as f32;
                *level = 10.0 * power.max(1e-12).log10();
                let start = self.gain;
                if self.decibels != wanted {
                    self.decibels += (wanted - self.decibels).clamp(-LIFT_STEP, LIFT_STEP);
                    self.gain = 10f32.powf(self.decibels / 20.0);
                }
                let step = (self.gain - start) / BLOCK as f32;
                for (index, sample) in block.iter_mut().enumerate() {
                    *sample *= start + step * index as f32;
                }
                *gains = [start, self.gain];
            }
            // Tests run side by side, and each starts from no lift.
            #[cfg(not(test))]
            super::set_lift(self.decibels);
            levels
        }

        /// Lowers the pair coming out of the network, [`INSIDE`] blocks
        /// after it went in, by what each of its samples was raised by.
        fn lower(&mut self, pair: &mut [f32]) {
            let blocks = pair.as_chunks_mut::<BLOCK>().0;
            for (block, [start, end]) in blocks.iter_mut().zip(self.inside) {
                let step = (end - start) / BLOCK as f32;
                for (index, sample) in block.iter_mut().enumerate() {
                    *sample /= start + step * index as f32;
                }
            }
            self.inside.copy_within(PAIR.., 0);
        }

        /// Takes the level of a block DeepFilterNet took for speech, as it
        /// was before the lift.
        fn speech(&mut self, level: f32) {
            if level < LIFT_FLOOR {
                return;
            }
            if self.levels.len() < LIFT_OVER {
                self.levels.push(level);
            } else {
                self.levels[self.next] = level;
                self.next = (self.next + 1) % LIFT_OVER;
            }
            if self.levels.len() < LIFT_AFTER {
                return;
            }
            self.scratch.clear();
            self.scratch.extend_from_slice(&self.levels);
            let tenth = self.scratch.len() - 1 - self.scratch.len() / 10;
            let (_, loud, _) = self.scratch.select_nth_unstable_by(tenth, f32::total_cmp);
            let wanted = (LIFT_TO - *loud).min(MOST_LIFT);
            self.wanted = if wanted < LEAST_LIFT { 0.0 } else { wanted };
        }
    }

    /// Takes out a microphone's noise, a pair of blocks at a time, and tells
    /// which blocks are speech.
    pub(crate) struct Denoiser {
        suppressor: Suppressor,
        network: Network,
        /// The attenuation limit in dB, and the share of the microphone it
        /// mixes back in.
        limit: f32,
        mix: f32,
        /// A pair's samples, in full scale, before and after DeepFilterNet;
        /// RNNoise uses a block of `noisy`.
        noisy: Vec<f32>,
        clean: Vec<f32>,
        /// RNNoise's output is a block behind: the input it lines up with.
        previous: Vec<f32>,
        /// Takes clicks out of DeepFilterNet's output while asked to.
        #[cfg(feature = "deep-filter")]
        declicker: Option<crate::declick::Declicker>,
        /// How many blocks in a row DeepFilterNet took for noise alone.
        #[cfg(feature = "deep-filter")]
        noise: u32,
        /// Brings a quiet microphone up for DeepFilterNet.
        #[cfg(feature = "deep-filter")]
        lift: Lift,
    }

    /// What becomes of the blocks the denoiser puts out.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Sent {
        /// The voice gate decides from their speech estimate, so in a pause
        /// DeepFilterNet runs only its encoder, unless a block of the pair
        /// isn't noise.
        Gated,
        /// They're sent, pauses too, as while push-to-talk's key is down.
        Always,
        /// They aren't, as while the key is up: DeepFilterNet runs only its
        /// encoder, which keeps its state and its speech estimate going, and
        /// puts out the strength's mix of the microphone.
        Never,
    }

    /// How far DeepFilterNet's output is behind its input, in samples.
    #[cfg(feature = "deep-filter")]
    const DEEP_FILTER_NET_LAG: usize = 3 * BLOCK;

    enum Network {
        #[cfg(feature = "deep-filter")]
        DeepFilterNet(Box<DfTract>),
        RNNoise(Box<nnnoiseless::DenoiseState<'static>>),
        /// RNNoise only hears speech; the block goes out as it came.
        Off(Box<nnnoiseless::DenoiseState<'static>>),
    }

    impl Denoiser {
        /// DeepFilterNet takes about 60 ms to load. If it doesn't, RNNoise
        /// stands in.
        pub(crate) fn new(suppressor: Suppressor, limit: f32) -> Self {
            Self::lifted_by(suppressor, limit, super::lift())
        }

        /// The same, its microphone lifted by `lift` dB to begin with.
        pub(crate) fn lifted_by(suppressor: Suppressor, limit: f32, lift: f32) -> Self {
            #[cfg(not(feature = "deep-filter"))]
            let _ = lift;
            let network = match suppressor {
                #[cfg(not(feature = "deep-filter"))]
                Suppressor::DeepFilterNet => Network::RNNoise(nnnoiseless::DenoiseState::new()),
                #[cfg(feature = "deep-filter")]
                Suppressor::DeepFilterNet => match deep_filter_net() {
                    Ok(network) => Network::DeepFilterNet(Box::new(network)),
                    Err(error) => {
                        tracing::warn!(?error, "DeepFilterNet didn't load; RNNoise stands in");
                        Network::RNNoise(nnnoiseless::DenoiseState::new())
                    }
                },
                Suppressor::RNNoise => Network::RNNoise(nnnoiseless::DenoiseState::new()),
                Suppressor::Off => Network::Off(nnnoiseless::DenoiseState::new()),
            };
            let mut denoiser = Self {
                suppressor,
                network,
                limit: f32::NAN,
                mix: 0.0,
                noisy: vec![0.0; PAIR * BLOCK],
                clean: vec![0.0; PAIR * BLOCK],
                previous: vec![0.0; BLOCK],
                #[cfg(feature = "deep-filter")]
                declicker: None,
                #[cfg(feature = "deep-filter")]
                noise: 0,
                #[cfg(feature = "deep-filter")]
                lift: Lift::new(lift),
            };
            denoiser.limit(limit);
            denoiser
        }

        /// Limits how far noise is turned down, in dB; [`super::FULL`] or
        /// more takes out all it can. libDF mixes the microphone back into
        /// its spectrum; RNNoise's output gets the same mix of the block it
        /// lines up with.
        pub(crate) fn limit(&mut self, decibels: f32) {
            if decibels == self.limit {
                return;
            }
            self.limit = decibels;
            self.mix = if decibels >= super::FULL {
                0.0
            } else {
                10f32.powf(-decibels.max(1.0) / 20.0)
            };
            #[cfg(feature = "deep-filter")]
            if let Network::DeepFilterNet(network) = &mut self.network {
                // libDF skips the network below 0.01 dB and calls every
                // block speech.
                network.set_atten_lim(decibels.max(1.0));
            }
        }

        /// The suppressor asked for, whichever stands in.
        pub(crate) fn suppressor(&self) -> Suppressor {
            self.suppressor
        }

        /// How far the microphone is lifted for DeepFilterNet now, in dB.
        #[cfg(all(test, feature = "deep-filter"))]
        pub(crate) fn lifted(&self) -> f32 {
            self.lift.decibels
        }

        /// Takes the noise out of two 10 ms blocks of mono, in 16-bit range,
        /// in place, and returns whether each is speech. DeepFilterNet's
        /// output is 30 ms behind its input, 31 with the declicker, RNNoise's
        /// 10 ms. `sent` holds for both blocks.
        ///
        /// `lightly`, DeepFilterNet runs only its encoder, a third of its
        /// work, which keeps its state and its speech estimate going, and
        /// the blocks pass as they came, at the same delay: for catching up
        /// when the microphone falls behind. RNNoise is cheap enough to run
        /// in full.
        pub(crate) fn pair(
            &mut self,
            pair: &mut [[f32; BLOCK]; PAIR],
            sent: Sent,
            lightly: bool,
        ) -> [bool; PAIR] {
            #[cfg(not(feature = "deep-filter"))]
            let _ = (sent, lightly);
            match &mut self.network {
                #[cfg(feature = "deep-filter")]
                Network::DeepFilterNet(network) => {
                    if super::declick() {
                        let declicker = self.declicker.get_or_insert_with(|| {
                            crate::declick::Declicker::new(DEEP_FILTER_NET_LAG)
                        });
                        for block in pair.iter() {
                            declicker.input(block);
                        }
                    } else {
                        self.declicker = None;
                    }
                    for (value, sample) in self.noisy.iter_mut().zip(pair.as_flattened()) {
                        *value = sample / FULL_SCALE;
                    }
                    let levels = self.lift.raise(&mut self.noisy);
                    let noisy = ArrayView2::from_shape((1, PAIR * BLOCK), &self.noisy).unwrap();
                    let clean =
                        ArrayViewMut2::from_shape((1, PAIR * BLOCK), &mut self.clean).unwrap();
                    // libDF skips its decoders below its lowest threshold,
                    // putting out the limit's mix of the block, and above
                    // its highest, passing the block as it is; they run for
                    // both blocks when either needs them.
                    network.min_db_thresh = match sent {
                        Sent::Never => f32::INFINITY,
                        Sent::Gated if self.noise >= PAUSE => NOISE_ONLY,
                        Sent::Gated | Sent::Always => f32::NEG_INFINITY,
                    };
                    network.max_db_erb_thresh = if lightly {
                        f32::NEG_INFINITY
                    } else {
                        GAINS_UP_TO
                    };
                    let mut snr = [0.0; PAIR];
                    if let Err(error) = network.process_frames(noisy, clean, &mut snr) {
                        tracing::warn!(%error, "DeepFilterNet failed on a pair of blocks");
                        self.clean.copy_from_slice(&self.noisy);
                        snr = [f32::MIN; PAIR];
                    }
                    self.lift.lower(&mut self.clean);
                    for (level, snr) in levels.into_iter().zip(snr) {
                        if snr >= SPEECH_SNR {
                            self.lift.speech(level);
                        }
                    }
                    for (sample, value) in pair.as_flattened_mut().iter_mut().zip(&self.clean) {
                        *sample = value * FULL_SCALE;
                    }
                    if let Some(declicker) = &mut self.declicker {
                        for block in pair.iter_mut() {
                            declicker.output(block);
                        }
                    }
                    snr.map(|snr| {
                        self.noise = if snr < NOISE_ONLY {
                            self.noise.saturating_add(1)
                        } else {
                            0
                        };
                        snr >= SPEECH_SNR
                    })
                }
                Network::RNNoise(network) => pair.each_mut().map(|block| {
                    let noisy = &mut self.noisy[..BLOCK];
                    noisy.copy_from_slice(block);
                    let probability = network.process_frame(block, noisy);
                    if self.mix > 0.0 {
                        for (sample, noisy) in block.iter_mut().zip(&self.previous) {
                            *sample += (noisy - *sample) * self.mix;
                        }
                    }
                    self.previous.copy_from_slice(noisy);
                    probability >= SPEECH_PROBABILITY
                }),
                Network::Off(network) => pair.each_ref().map(|block| {
                    network.process_frame(&mut self.clean[..BLOCK], block) >= SPEECH_PROBABILITY
                }),
            }
        }
    }

    /// DeepFilterNet 3 with both its stages on every block outside a pause
    /// ([`PAUSE`]), as libDF's own command line runs them on every block. The
    /// library's defaults skip deep filtering above
    /// 20 dB SNR and gains above 30, which dulled clean speech (PESQ 3.91
    /// rather than 4.53) and took up to 5 dB off speech over a fan.
    #[cfg(feature = "deep-filter")]
    fn deep_filter_net() -> anyhow::Result<DfTract> {
        let settings = RuntimeParams::default()
            .with_thresholds(-15.0, GAINS_UP_TO, GAINS_UP_TO)
            .with_frames(PAIR);
        DfTract::new(DfParams::default(), &settings)
    }

    #[cfg(all(test, feature = "deep-filter"))]
    mod tests {
        use super::*;

        /// A sine at `level` RMS dBFS, in full scale, `blocks` long.
        fn tone(level: f32, blocks: usize) -> Vec<f32> {
            let peak = 10f32.powf(level / 20.0) * std::f32::consts::SQRT_2;
            (0..blocks * BLOCK)
                .map(|index| peak * (index as f32 * 0.05).sin())
                .collect()
        }

        /// Puts `input` through the lift as the network's delay would: in
        /// raised, out three blocks later lowered.
        fn through(lift: &mut Lift, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
            let mut inside = std::collections::VecDeque::from(vec![0.0; DEEP_FILTER_NET_LAG]);
            let (mut raised, mut output) = (Vec::new(), Vec::new());
            for pair in input.as_chunks::<{ PAIR * BLOCK }>().0 {
                let mut pair = pair.to_vec();
                lift.raise(&mut pair);
                raised.extend_from_slice(&pair);
                inside.extend(pair);
                let mut out: Vec<f32> = inside.drain(..PAIR * BLOCK).collect();
                lift.lower(&mut out);
                output.extend(out);
            }
            (raised, output)
        }

        #[test]
        fn a_quiet_microphone_is_lifted_by_its_loudest_tenth_of_speech() {
            let mut lift = Lift::new(0.0);
            // Under a second of speech says nothing yet.
            for _ in 0..LIFT_AFTER - 1 {
                lift.speech(-34.0);
            }
            assert_eq!(lift.wanted, 0.0);
            lift.speech(-34.0);
            assert_eq!(lift.wanted, 14.0);
            // The quiet ends of words don't count, nor does near silence.
            for _ in 0..LIFT_OVER * 4 / 5 {
                lift.speech(-55.0);
                lift.speech(-90.0);
            }
            assert_eq!(lift.wanted, 14.0);
            // Louder speech brings it down once it's over a tenth of the
            // last 5 s.
            for _ in 0..LIFT_OVER / 10 {
                lift.speech(-26.0);
            }
            assert_eq!(lift.wanted, 14.0);
            lift.speech(-26.0);
            assert_eq!(lift.wanted, 6.0);
            // A microphone too quiet to tell gets the most.
            let mut lift = Lift::new(0.0);
            for _ in 0..LIFT_AFTER {
                lift.speech(-60.0);
            }
            assert_eq!(lift.wanted, MOST_LIFT);
        }

        #[test]
        fn a_microphone_loud_enough_stays_as_it_is_to_the_bit() {
            let mut lift = Lift::new(0.0);
            for _ in 0..LIFT_OVER {
                lift.speech(LIFT_TO - LEAST_LIFT + 0.5);
            }
            assert_eq!(lift.wanted, 0.0);
            let input = tone(-22.0, 20);
            let (raised, output) = through(&mut lift, &input);
            assert_eq!(raised, input);
            assert_eq!(output[DEEP_FILTER_NET_LAG..], input[..17 * BLOCK]);
        }

        #[test]
        fn what_goes_in_lifted_comes_out_at_its_level() {
            let mut lift = Lift::new(0.0);
            for _ in 0..LIFT_AFTER {
                lift.speech(-34.0);
            }
            let input = tone(-40.0, 200);
            let (raised, output) = through(&mut lift, &input);
            assert!((lift.decibels - 14.0).abs() < 1e-3, "{} dB", lift.decibels);
            let level = |samples: &[f32]| {
                10.0 * (samples.iter().map(|sample| sample * sample).sum::<f32>()
                    / samples.len() as f32)
                    .log10()
            };
            // A second in, it's 10 dB up; from 1.4 s, 14.
            let second = level(&raised[99 * BLOCK..101 * BLOCK]);
            assert!((second + 30.0).abs() < 0.2, "{second} dBFS a second in");
            let end = level(&raised[150 * BLOCK..]);
            assert!((end + 26.0).abs() < 0.1, "{end} dBFS at the end");
            for (at, (out, came)) in output[DEEP_FILTER_NET_LAG..].iter().zip(&input).enumerate() {
                assert!(
                    (out - came).abs() <= came.abs() * 1e-5,
                    "sample {at}: {out} for {came}"
                );
            }
        }

        /// A lift on its way down goes through DeepFilterNet itself and
        /// comes out at the level the microphone had: run lightly, which
        /// passes the microphone through the network's frames as it came,
        /// the output is the input, as late as ever. A block out of step
        /// would leave it 0.1 dB off, 38 dB under the signal.
        #[test]
        fn a_moving_lift_comes_out_of_deep_filter_net_at_its_level() {
            let mut denoiser = Denoiser::lifted_by(Suppressor::DeepFilterNet, 30.0, 14.0);
            assert_eq!(denoiser.lifted(), 14.0);
            denoiser.lift.wanted = 0.0;
            let mut seed = 5u32;
            // About -40 dBFS.
            let input: Vec<f32> = (0..160 * BLOCK)
                .map(|index| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let noise = (seed >> 16) as f32 / 65536.0 * 100.0 - 50.0;
                    noise + 450.0 * (index as f32 * 0.037).sin()
                })
                .collect();
            let mut output = Vec::with_capacity(input.len());
            for noisy in input.as_chunks::<{ PAIR * BLOCK }>().0 {
                let mut pair = [[0.0; BLOCK]; PAIR];
                pair.as_flattened_mut().copy_from_slice(noisy);
                denoiser.pair(&mut pair, Sent::Always, true);
                output.extend_from_slice(pair.as_flattened());
            }
            assert_eq!(denoiser.lifted(), 0.0);
            let lag = DEEP_FILTER_NET_LAG
                + if crate::noise::declick() {
                    crate::declick::DELAY
                } else {
                    0
                };
            // While it moved, the first 1.4 s.
            let (mut signal, mut error) = (0.0, 0.0);
            for at in 10 * BLOCK..140 * BLOCK {
                let came = input[at - lag];
                signal += came * came;
                error += (output[at] - came).powi(2);
            }
            let below = 10.0 * (signal / error).log10();
            assert!(below > 50.0, "passed {below} dB above the error");
        }

        #[test]
        fn a_call_starts_from_the_lift_the_last_had() {
            let mut lift = Lift::new(14.0);
            let input = tone(-40.0, 4);
            let (raised, _) = through(&mut lift, &input);
            for (raised, came) in raised.iter().zip(&input) {
                assert!((raised / came - 5.011_872).abs() < 1e-4 || *came == 0.0);
            }
            // Past the most, it's the most.
            assert_eq!(Lift::new(60.0).decibels, MOST_LIFT);
            assert_eq!(Lift::new(-3.0).decibels, 0.0);
        }
    }
}

#[cfg(all(test, feature = "discord"))]
mod tests {
    #[cfg(feature = "deep-filter")]
    use std::fmt::Write as _;
    #[cfg(feature = "deep-filter")]
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_saved_deep_filter_preference_survives_a_lightweight_build() {
        let saved: Suppressor = serde_json::from_str(r#""deepfilternet""#).unwrap();
        assert_eq!(serde_json::to_string(&saved).unwrap(), r#""deepfilternet""#);
        assert_eq!(saved.effective(), Suppressor::choices()[0]);
        #[cfg(not(feature = "deep-filter"))]
        assert_eq!(
            Suppressor::choices(),
            &[Suppressor::RNNoise, Suppressor::Off]
        );
        #[cfg(feature = "deep-filter")]
        assert_eq!(saved.effective(), Suppressor::DeepFilterNet);
    }

    /// What's left of 2 s of steady noise after a denoiser, in dB below it.
    fn turned_down(suppressor: Suppressor, strength: Strength) -> f32 {
        let mut denoiser = Denoiser::new(suppressor, strength.limit());
        let (mut seed, mut before, mut after) = (1u32, 0.0, 0.0);
        for index in 0..100 {
            let mut pair = [[0.0; BLOCK]; PAIR];
            for sample in pair.as_flattened_mut() {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *sample = (seed >> 16) as f32 / 65536.0 * 2000.0 - 1000.0;
            }
            let energy = |pair: &[[f32; BLOCK]; PAIR]| {
                pair.as_flattened()
                    .iter()
                    .map(|sample| sample * sample)
                    .sum::<f32>()
            };
            // The networks take a while to learn the noise.
            if index >= 50 {
                before += energy(&pair);
            }
            denoiser.pair(&mut pair, Sent::Gated, false);
            if index >= 50 {
                after += energy(&pair);
            }
        }
        10.0 * (before / after).log10()
    }

    #[test]
    fn a_lighter_strength_leaves_more_noise_and_off_leaves_it_all() {
        for &suppressor in Suppressor::choices() {
            if suppressor == Suppressor::Off {
                continue;
            }
            let [full, medium, light] =
                [Strength::Full, Strength::Medium, Strength::Light].map(|strength| {
                    let down = turned_down(suppressor, strength);
                    // DeepFilterNet takes white noise down to its limit;
                    // RNNoise hardly hears it as noise.
                    if suppressor == Suppressor::DeepFilterNet && strength != Strength::Full {
                        assert!(
                            (down - strength.limit()).abs() < 1.0,
                            "{strength:?}: {down} dB"
                        );
                    }
                    down
                });
            assert!(
                full > medium && medium > light && light > 0.0,
                "{suppressor:?}"
            );
        }
        assert_eq!(turned_down(Suppressor::Off, Strength::Full), 0.0);
    }

    /// Run lightly, as when the microphone falls behind, DeepFilterNet
    /// passes the microphone through as it came, as late as its own output,
    /// so switching between the two doesn't jump.
    #[cfg(feature = "deep-filter")]
    #[test]
    fn deep_filter_net_run_lightly_passes_the_block_at_its_delay() {
        let mut denoiser = Denoiser::new(Suppressor::DeepFilterNet, Strength::Medium.limit());
        let mut seed = 7u32;
        let input: Vec<f32> = (0..160 * BLOCK)
            .map(|index| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 16) as f32 / 65536.0 * 600.0 - 300.0;
                noise + 3000.0 * (index as f32 * 0.037).sin()
            })
            .collect();
        let mut output = Vec::with_capacity(input.len());
        for (index, noisy) in input.as_chunks::<{ PAIR * BLOCK }>().0.iter().enumerate() {
            let mut pair = [[0.0; BLOCK]; PAIR];
            pair.as_flattened_mut().copy_from_slice(noisy);
            // Sent whatever it is, as push-to-talk's held key sends it: a
            // steady tone would otherwise make a pause.
            denoiser.pair(&mut pair, Sent::Always, index >= 50);
            output.extend_from_slice(pair.as_flattened());
        }
        let lag = 3 * BLOCK + if declick() { crate::declick::DELAY } else { 0 };
        // A block for the frames that overlap the switch.
        let (mut signal, mut error) = (0.0, 0.0);
        for at in 102 * BLOCK..output.len() {
            let came = input[at - lag];
            signal += came * came;
            error += (output[at] - came).powi(2);
        }
        let below = 10.0 * (signal / error).log10();
        assert!(below > 40.0, "passed {below} dB above the error");
    }

    /// libDF's networks run once for a pair of blocks, and each block comes
    /// out as it does from networks run once for each.
    #[cfg(feature = "deep-filter")]
    #[test]
    fn deep_filter_net_takes_a_pair_as_it_takes_one_block_at_a_time() {
        let mut seed = 3u32;
        let input: Vec<f32> = (0..200 * BLOCK)
            .map(|index| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 16) as f32 / 65536.0 * 0.02 - 0.01;
                // A voice-like tone, on for half a second at a time.
                let on = (index / 24_000) % 2 == 0;
                noise
                    + if on {
                        0.2 * (index as f32 * 0.021).sin()
                    } else {
                        0.0
                    }
            })
            .collect();
        let run = |frames: usize| {
            let settings = df::tract::RuntimeParams::default()
                .with_thresholds(-15.0, 35.0, 35.0)
                .with_atten_lim(30.0)
                .with_frames(frames);
            let mut network =
                df::tract::DfTract::new(df::tract::DfParams::default(), &settings).unwrap();
            network.min_db_thresh = f32::NEG_INFINITY;
            let (mut output, mut clean) = (Vec::new(), vec![0.0; frames * BLOCK]);
            let mut snr = vec![0.0; frames];
            for noisy in input.chunks_exact(frames * BLOCK) {
                network
                    .process_frames(
                        ndarray::ArrayView2::from_shape((1, frames * BLOCK), noisy).unwrap(),
                        ndarray::ArrayViewMut2::from_shape((1, frames * BLOCK), &mut clean)
                            .unwrap(),
                        &mut snr,
                    )
                    .unwrap();
                output.extend_from_slice(&clean);
            }
            output
        };
        let (one, pairs) = (run(1), run(PAIR));
        let signal: f32 = one.iter().map(|sample| sample * sample).sum();
        let error: f32 = one.iter().zip(&pairs).map(|(a, b)| (a - b).powi(2)).sum();
        let below = 10.0 * (signal / error).log10();
        assert!(below > 100.0, "pairs differ {below} dB below the signal");
    }

    /// Runs a recording through both suppressors alone, without the rest of
    /// the microphone's processing: raw mono f32 48 kHz in full scale from
    /// `YAPFAST_NOISE_IN`, written to `YAPFAST_NOISE_OUT` + `deepfilternet.f32` and
    /// `rnnoise.f32`, with a CSV beside each of every block's microseconds
    /// (half its pair's),
    /// DeepFilterNet's SNR estimate and RNNoise's speech probability, each
    /// on the recording as it is, whether the suppressor took the block for
    /// speech, and the lift it had, in dB. It
    /// prints how long DeepFilterNet took to load and the memory it took.
    /// `YAPFAST_NOISE_LIMIT` limits the attenuation, in dB.
    /// `YAPFAST_NOISE_LIFT=off` leaves a quiet microphone as it is for
    /// DeepFilterNet; a number is the lift in dB it starts from.
    /// `YAPFAST_NOISE_ONLY=deepfilternet` runs it alone, without the two
    /// estimates.
    #[cfg(feature = "deep-filter")]
    #[test]
    #[ignore = "needs YAPFAST_NOISE_IN and YAPFAST_NOISE_OUT"]
    fn compares_suppressors() {
        let input: Vec<f32> = std::fs::read(std::env::var("YAPFAST_NOISE_IN").unwrap())
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes) * 32768.0)
            .collect();
        let out = std::env::var("YAPFAST_NOISE_OUT").unwrap();
        let resident = || {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let line = status
                .lines()
                .find(|line| line.starts_with("VmRSS:"))
                .unwrap();
            line.split_whitespace()
                .nth(1)
                .unwrap()
                .parse::<f64>()
                .unwrap()
                / 1024.0
        };
        let (before, started) = (resident(), Instant::now());
        let limit =
            std::env::var("YAPFAST_NOISE_LIMIT").map_or(FULL, |limit| limit.parse().unwrap());
        if std::env::var("YAPFAST_DECLICK").is_ok_and(|value| value == "off") {
            set_declick(false);
        }
        let lift = match std::env::var("YAPFAST_NOISE_LIFT").as_deref() {
            Ok("off") => {
                set_lifting(false);
                0.0
            }
            Ok(lift) => lift.parse().unwrap(),
            Err(_) => 0.0,
        };
        let mut denoisers = vec![Denoiser::lifted_by(Suppressor::DeepFilterNet, limit, lift)];
        println!(
            "DeepFilterNet loaded in {:?}, taking {:.1} MiB",
            started.elapsed(),
            resident() - before
        );
        let alone = std::env::var("YAPFAST_NOISE_ONLY").is_ok_and(|only| only == "deepfilternet");
        if !alone {
            denoisers.push(Denoiser::new(Suppressor::RNNoise, limit));
        }
        let mut snr = df::tract::DfTract::new(
            df::tract::DfParams::default(),
            &df::tract::RuntimeParams::default(),
        )
        .unwrap();
        let mut vad = nnnoiseless::DenoiseState::new();
        let mut scratch = vec![0.0; BLOCK];
        for mut denoiser in denoisers {
            let suppressor = denoiser.suppressor();
            let (mut samples, mut rows) = (Vec::new(), String::from("us,snr,vad,speech,lift\n"));
            let mut times = Vec::new();
            for noisy in input.as_chunks::<{ PAIR * BLOCK }>().0 {
                let mut pair = [[0.0; BLOCK]; PAIR];
                pair.as_flattened_mut().copy_from_slice(noisy);
                let started = Instant::now();
                let speech = denoiser.pair(&mut pair, Sent::Gated, false);
                // Each block of the pair takes half its time.
                let took = started.elapsed().as_secs_f64() * 1e6 / PAIR as f64;
                let lifted = denoiser.lifted();
                for ((noisy, block), speech) in
                    noisy.as_chunks::<BLOCK>().0.iter().zip(&pair).zip(speech)
                {
                    times.push(took);
                    let (mut estimate, mut probability) = (f32::NAN, f32::NAN);
                    if !alone {
                        let scaled: Vec<f32> =
                            noisy.iter().map(|sample| sample / 32768.0).collect();
                        estimate = snr
                            .process(
                                ndarray::ArrayView2::from_shape((1, BLOCK), &scaled).unwrap(),
                                ndarray::ArrayViewMut2::from_shape((1, BLOCK), &mut scratch)
                                    .unwrap(),
                            )
                            .unwrap();
                        probability = vad.process_frame(&mut scratch, noisy);
                    }
                    let _ = writeln!(
                        rows,
                        "{took:.1},{estimate:.2},{probability:.3},{},{lifted:.2}",
                        u8::from(speech)
                    );
                    samples.extend(
                        block
                            .iter()
                            .flat_map(|sample| (sample / 32768.0).to_le_bytes()),
                    );
                }
            }
            let name = format!("{suppressor:?}").to_lowercase();
            std::fs::write(format!("{out}{name}.f32"), samples).unwrap();
            std::fs::write(format!("{out}{name}.csv"), rows).unwrap();
            times.sort_by(f64::total_cmp);
            let mean = times.iter().sum::<f64>() / times.len() as f64;
            println!(
                "{name}: {} blocks, mean {mean:.0} us, median {:.0} us, p99 {:.0} us, max {:.0} us",
                times.len(),
                times[times.len() / 2],
                times[times.len() * 99 / 100],
                times[times.len() - 1],
            );
        }
    }
}
