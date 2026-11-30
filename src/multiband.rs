//! The multiband compressor: the crossover in [`crate::crossover`] feeding one compressor per
//! band, built from the blocks in [`crate::dynamics`], for up to two channels.
//!
//! ```text
//! input gain ─┬─ crossover ─┬─ low  ── compressor ─┐
//!             │             ├─ mid  ── compressor ─┼─ solo/mute ─ sum ─┐
//!             │             └─ high ── compressor ─┘                   ├─ mix ─ output gain
//!             └─ allpass (the crossover's phase shift) ─── dry ────────┘
//! ```

use crate::crossover::{Crossover, BANDS, SPLITS};
use crate::dynamics::detector::{self, Detection, LevelDetector};
use crate::dynamics::envelope::Ballistics;
use crate::dynamics::gain_computer::GainComputer;
use crate::dynamics::{db_to_gain, FLOOR_DB};

pub const MAX_CHANNELS: usize = 2;
/// The loudest level the detectors report, in dB.
const MAX_LEVEL_DB: f32 = 200.0;

/// One band's knobs and switches.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BandSettings {
    pub curve: GainComputer,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
    /// Only the soloed bands are heard (ADR 0005).
    pub solo: bool,
    /// The band is left out of the compressed sound.
    pub mute: bool,
    /// The band passes uncompressed and without makeup.
    pub bypass: bool,
}

impl BandSettings {
    pub fn new(threshold_db: f32, attack_ms: f32, release_ms: f32) -> Self {
        Self {
            curve: GainComputer { threshold_db, ratio: 3.0, knee_db: 6.0 },
            attack_ms,
            release_ms,
            makeup_db: 0.0,
            solo: false,
            mute: false,
            bypass: false,
        }
    }
}

/// Everything the knobs set. Cheap to build every sample: the compressor only recomputes
/// coefficients when a value changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub crossovers: [f32; SPLITS],
    pub bands: [BandSettings; BANDS],
    pub detection: Detection,
    pub input_db: f32,
    pub output_db: f32,
    /// The compressed sound over the dry one, 0 to 1.
    pub mix: f32,
    /// Stereo link, 0 to 1 (see [`detector::link`]).
    pub link: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            crossovers: [120.0, 2_500.0],
            bands: [
                BandSettings::new(-18.0, 20.0, 200.0),
                BandSettings::new(-18.0, 10.0, 150.0),
                BandSettings::new(-18.0, 5.0, 100.0),
            ],
            detection: Detection::Peak,
            input_db: 0.0,
            output_db: 0.0,
            mix: 1.0,
            link: 1.0,
        }
    }
}

impl Settings {
    /// Whether each band is heard, after solo and mute.
    pub fn audible(&self) -> [bool; BANDS] {
        let any_solo = self.bands.iter().any(|b| b.solo);
        std::array::from_fn(|i| {
            let b = &self.bands[i];
            if any_solo {
                b.solo
            } else {
                !b.mute
            }
        })
    }

    pub fn any_solo(&self) -> bool {
        self.bands.iter().any(|b| b.solo)
    }
}

/// What one sample did, for the meters.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    /// Each band's deepest gain reduction across the channels, in dB (zero or negative).
    pub gain_reduction_db: [f32; BANDS],
}

/// One band's compressor for every channel.
struct Band {
    detectors: [LevelDetector; MAX_CHANNELS],
    envelopes: [Ballistics; MAX_CHANNELS],
}

pub struct MultibandCompressor {
    settings: Settings,
    crossover: Crossover<MAX_CHANNELS>,
    bands: [Band; BANDS],
}

impl MultibandCompressor {
    pub fn new(sample_rate: f32) -> Self {
        let settings = Settings::default();
        let mut compressor = Self {
            settings,
            crossover: Crossover::new(sample_rate, settings.crossovers),
            bands: std::array::from_fn(|_| Band {
                detectors: std::array::from_fn(|_| LevelDetector::new(sample_rate)),
                envelopes: std::array::from_fn(|_| Ballistics::new(sample_rate)),
            }),
        };
        compressor.apply(&settings);
        compressor
    }

    fn apply(&mut self, s: &Settings) {
        self.crossover.set_freqs(s.crossovers);
        for (band, b) in self.bands.iter_mut().zip(&s.bands) {
            for c in 0..MAX_CHANNELS {
                band.detectors[c].set_mode(s.detection);
                band.envelopes[c].set_times(b.attack_ms, b.release_ms, false);
            }
        }
        self.settings = *s;
    }

    /// Takes new settings. Only does work when something changed.
    pub fn set(&mut self, settings: &Settings) {
        if *settings != self.settings {
            let s = *settings;
            self.apply(&s);
        }
    }

    /// The crossover frequencies in use, after spacing.
    pub fn crossovers(&self) -> [f32; SPLITS] {
        self.crossover.freqs()
    }

    pub fn reset(&mut self) {
        self.crossover.reset();
        for band in &mut self.bands {
            for c in 0..MAX_CHANNELS {
                band.detectors[c].reset();
                band.envelopes[c].reset();
            }
        }
    }

    /// Flushes denormals from the filters and envelopes. Call once per block.
    pub fn flush(&mut self) {
        self.crossover.flush();
        for band in &mut self.bands {
            for envelope in &mut band.envelopes {
                envelope.flush();
            }
        }
    }

    /// Processes one sample of each channel.
    pub fn process(&mut self, input: &[f32], output: &mut [f32]) -> Frame {
        let channels = input.len().min(output.len()).min(MAX_CHANNELS);
        let s = self.settings;
        let in_gain = db_to_gain(s.input_db);
        let out_gain = db_to_gain(s.output_db);

        let mut split = [[0.0; BANDS]; MAX_CHANNELS];
        let mut dry = [0.0; MAX_CHANNELS];
        for c in 0..channels {
            let x = input[c] * in_gain;
            split[c] = self.crossover.split(c, x);
            dry[c] = self.crossover.allpass(c, x);
        }

        let audible = s.audible();
        let mut wet = [0.0; MAX_CHANNELS];
        let mut frame = Frame { gain_reduction_db: [0.0; BANDS] };
        for (i, (band, b)) in self.bands.iter_mut().zip(&s.bands).enumerate() {
            let mut levels = [FLOOR_DB; MAX_CHANNELS];
            for c in 0..channels {
                // A wild sample would read as +∞ dB, and ∞·0 on an ∞:1 curve is NaN.
                levels[c] = band.detectors[c].process(split[c][i]).min(MAX_LEVEL_DB);
            }
            detector::link(&mut levels[..channels], s.link);
            let makeup = db_to_gain(b.makeup_db);
            for c in 0..channels {
                // The envelope keeps running while bypassed, so turning compression back on
                // doesn't start from nothing.
                let reduction = band.envelopes[c].process(b.curve.gain_reduction(levels[c]));
                let gain = if b.bypass { 1.0 } else { db_to_gain(reduction) * makeup };
                if !b.bypass {
                    frame.gain_reduction_db[i] = frame.gain_reduction_db[i].min(reduction);
                }
                if audible[i] {
                    wet[c] += split[c][i] * gain;
                }
            }
        }

        // Soloing is for listening to a band, so it hears the band alone, whatever the mix.
        let mix = if s.any_solo() { 1.0 } else { s.mix };
        for c in 0..channels {
            output[c] = (dry[c] * (1.0 - mix) + wet[c] * mix) * out_gain;
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dynamics::gain_to_db;
    use std::f32::consts::TAU;

    const RATES: [f32; 3] = [44_100.0, 48_000.0, 96_000.0];

    fn tone(freq: f32, amplitude: f32, rate: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| amplitude * (TAU * freq * i as f32 / rate).sin()).collect()
    }

    fn mono(comp: &mut MultibandCompressor, input: &[f32]) -> Vec<f32> {
        input
            .iter()
            .enumerate()
            .map(|(i, &x)| {
                let mut out = [0.0];
                comp.process(&[x], &mut out);
                if i % 64 == 63 {
                    comp.flush();
                }
                out[0]
            })
            .collect()
    }

    fn rms_db(x: &[f32]) -> f32 {
        gain_to_db((x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt())
    }

    /// Settings that never compress: a 1:1 ratio everywhere.
    fn neutral() -> Settings {
        let mut s = Settings::default();
        for b in &mut s.bands {
            b.curve.ratio = 1.0;
        }
        s
    }

    /// RMS of the output against the input at `freq`, in dB.
    fn gain_at(s: &Settings, freq: f32, amplitude: f32, rate: f32) -> f32 {
        let mut comp = MultibandCompressor::new(rate);
        comp.set(s);
        let n = rate as usize;
        let input = tone(freq, amplitude, rate, n);
        let out = mono(&mut comp, &input);
        rms_db(&out[n / 2..]) - rms_db(&input[n / 2..])
    }

    #[test]
    fn neutral_settings_are_flat_at_every_sample_rate() {
        for rate in RATES {
            for &mix in &[1.0, 0.5, 0.0] {
                let s = Settings { mix, ..neutral() };
                for freq in [25.0, 80.0, 120.0, 400.0, 2_500.0, 6_000.0, 15_000.0] {
                    let g = gain_at(&s, freq, 0.5, rate);
                    assert!(g.abs() < 0.1, "{rate} Hz, mix {mix}, {freq} Hz: {g} dB");
                }
            }
        }
    }

    #[test]
    fn below_every_threshold_is_flat_with_the_default_ratios() {
        // The defaults compress, but a quiet signal stays under the knees.
        for freq in [60.0, 1_000.0, 8_000.0] {
            let g = gain_at(&Settings::default(), freq, 0.01, 48_000.0);
            assert!(g.abs() < 0.1, "{freq}: {g}");
        }
    }

    #[test]
    fn a_band_only_compresses_its_own_range() {
        // Only the low band compresses, hard: a loud bass note loses level, a loud treble
        // note keeps all of it.
        let mut s = neutral();
        s.bands[0].curve = GainComputer { threshold_db: -30.0, ratio: f32::INFINITY, knee_db: 0.0 };
        for rate in RATES {
            let bass = gain_at(&s, 50.0, 0.5, rate);
            let treble = gain_at(&s, 8_000.0, 0.5, rate);
            assert!(bass < -15.0, "{rate}: bass {bass}");
            assert!(treble.abs() < 0.1, "{rate}: treble {treble}");
        }
    }

    #[test]
    fn gain_reduction_is_reported_per_band() {
        let mut s = neutral();
        s.bands[2].curve = GainComputer { threshold_db: -30.0, ratio: 4.0, knee_db: 0.0 };
        let mut comp = MultibandCompressor::new(48_000.0);
        comp.set(&s);
        let input: Vec<f32> = tone(60.0, 0.5, 48_000.0, 24_000)
            .iter()
            .zip(tone(9_000.0, 0.5, 48_000.0, 24_000))
            .map(|(a, b)| a + b)
            .collect();
        let mut last = Frame { gain_reduction_db: [0.0; BANDS] };
        for &x in &input {
            last = comp.process(&[x], &mut [0.0]);
        }
        // 1:1 bands: nothing but rounding.
        assert!(last.gain_reduction_db[0] > -0.001, "{:?}", last.gain_reduction_db);
        assert!(last.gain_reduction_db[1] > -0.001, "{:?}", last.gain_reduction_db);
        assert!(last.gain_reduction_db[2] < -10.0, "{:?}", last.gain_reduction_db);
    }

    #[test]
    fn mute_and_solo_pick_the_bands_heard() {
        let rate = 48_000.0;
        let mut muted = neutral();
        muted.bands[1].mute = true;
        assert!(gain_at(&muted, 800.0, 0.5, rate) < -30.0);
        assert!(gain_at(&muted, 40.0, 0.5, rate).abs() < 0.2);
        assert!(gain_at(&muted, 12_000.0, 0.5, rate).abs() < 0.2);

        let mut soloed = neutral();
        soloed.bands[0].solo = true;
        // Solo wins over mute, and hears the band alone even with a dry mix.
        soloed.bands[0].mute = true;
        soloed.mix = 0.0;
        assert!(gain_at(&soloed, 40.0, 0.5, rate).abs() < 0.2);
        assert!(gain_at(&soloed, 800.0, 0.5, rate) < -30.0);
        assert!(gain_at(&soloed, 12_000.0, 0.5, rate) < -30.0);

        // Two soloed bands.
        soloed.bands[2].solo = true;
        assert!(gain_at(&soloed, 12_000.0, 0.5, rate).abs() < 0.2);
        assert!(gain_at(&soloed, 800.0, 0.5, rate) < -30.0);
    }

    #[test]
    fn bypass_leaves_the_band_uncompressed() {
        let mut s = neutral();
        s.bands[0].curve = GainComputer { threshold_db: -40.0, ratio: f32::INFINITY, knee_db: 0.0 };
        s.bands[0].makeup_db = 6.0;
        s.bands[0].bypass = true;
        assert!(gain_at(&s, 50.0, 0.5, 48_000.0).abs() < 0.1);
    }

    #[test]
    fn makeup_and_global_gains() {
        let mut s = neutral();
        s.bands[1].makeup_db = 6.0;
        assert!((gain_at(&s, 800.0, 0.1, 48_000.0) - 6.0).abs() < 0.2);
        let s = Settings { input_db: -6.0, output_db: 3.0, ..neutral() };
        assert!((gain_at(&s, 800.0, 0.1, 48_000.0) + 3.0).abs() < 0.1);
    }

    #[test]
    fn half_mix_is_coherent_with_the_dry_sound() {
        // Wet muted, half mix: just the dry half, -6 dB, at every frequency: no comb filter
        // from the crossover's phase shift.
        let mut s = neutral();
        for b in &mut s.bands {
            b.mute = true;
        }
        s.mix = 0.5;
        for freq in [50.0, 120.0, 1_000.0, 2_500.0, 10_000.0] {
            let g = gain_at(&s, freq, 0.5, 48_000.0);
            assert!((g + 6.02).abs() < 0.1, "{freq}: {g}");
        }
    }

    #[test]
    fn stereo_link_shares_each_bands_gain_reduction() {
        let mut s = neutral();
        s.bands[1].curve = GainComputer { threshold_db: -20.0, ratio: f32::INFINITY, knee_db: 0.0 };
        let quiet_side = |link: f32| {
            let mut comp = MultibandCompressor::new(48_000.0);
            comp.set(&Settings { link, ..s });
            let (loud, quiet) = (tone(800.0, 1.0, 48_000.0, 24_000), tone(800.0, 0.01, 48_000.0, 24_000));
            let mut out = Vec::new();
            for i in 0..24_000 {
                let mut o = [0.0; 2];
                comp.process(&[loud[i], quiet[i]], &mut o);
                out.push(o[1]);
            }
            rms_db(&out[12_000..]) - rms_db(&quiet[12_000..])
        };
        assert!(quiet_side(0.0).abs() < 0.2);
        assert!(quiet_side(1.0) < -15.0, "{}", quiet_side(1.0));
    }

    #[test]
    fn no_nans_or_denormals_under_abuse() {
        for rate in RATES {
            let mut comp = MultibandCompressor::new(rate);
            let mut s = Settings::default();
            for b in &mut s.bands {
                b.curve = GainComputer { threshold_db: -60.0, ratio: f32::INFINITY, knee_db: 24.0 };
                b.attack_ms = 0.05;
                b.makeup_db = 24.0;
            }
            s.input_db = 24.0;
            comp.set(&s);
            let mut input = tone(30.0, 1.0, rate, 20_000);
            input.extend(std::iter::repeat_n(0.0, 200_000));
            input[100] = 1e6;
            input[101] = -1e6;
            for (i, &x) in input.iter().enumerate() {
                if i % 1_000 == 0 {
                    s.crossovers = [20.0 + (i % 7_000) as f32, 30_000.0 - (i % 5_000) as f32];
                    comp.set(&s);
                }
                let mut o = [0.0; 2];
                comp.process(&[x, -x], &mut o);
                if i % 64 == 63 {
                    comp.flush();
                }
                for y in o {
                    assert!(y.is_finite(), "{rate}: sample {i} is {y}");
                    if i > 150_000 {
                        assert!(y == 0.0 || y.is_normal(), "{rate}: sample {i} is {y}");
                    }
                }
            }
        }
    }

    #[test]
    fn processing_never_allocates() {
        let mut comp = MultibandCompressor::new(96_000.0);
        let input = tone(440.0, 1.0, 96_000.0, 20_000);
        nice_assert_no_alloc::assert_no_alloc(|| {
            for (i, &x) in input.iter().enumerate() {
                let mut s = Settings::default();
                s.crossovers[0] = 100.0 + (i % 300) as f32;
                s.bands[i % 3].solo = i % 5 == 0;
                s.detection = if i % 2 == 0 { Detection::Peak } else { Detection::Rms };
                comp.set(&s);
                let mut out = [0.0; 2];
                comp.process(&[x, -x], &mut out);
            }
            comp.flush();
        });
    }
}
