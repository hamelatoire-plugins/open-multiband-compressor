#![allow(clippy::needless_range_loop)]
//! The crossover: Linkwitz-Riley 4th-order (24 dB/oct) filters that split the signal into
//! three bands, with allpass compensation so the bands add back up to a flat response (ADR
//! 0003).
//!
//! Every filter here is a second-order Butterworth section (Q = 1/√2) built as a trapezoidal
//! (TPT) state-variable filter, as in Open Parametric EQ. One section gives a low-pass, a
//! high-pass and an allpass of its input at once:
//!
//! ```text
//! LP = 1 / D     HP = s² / D     AP = (s² - √2·s + 1) / D     D = s² + √2·s + 1
//! ```
//!
//! An LR4 low-pass is two Butterworth low-passes in series, and an LR4 high-pass two
//! high-passes, so `LR4 LP + LR4 HP = (1 + s⁴) / D² = AP`: the two halves of one split add up to
//! a second-order allpass at the crossover frequency, flat in magnitude. The TPT integrators
//! make each section the bilinear transform of its analog prototype, so the same identity holds
//! for the digital filters.
//!
//! The three bands come from two splits:
//!
//! ```text
//!            ┌─ LP(f1) ── AP(f2) ─────────── low
//! input ─────┤
//!            └─ HP(f1) ──┬─ LP(f2) ───────── mid
//!                        └─ HP(f2) ───────── high
//! ```
//!
//! The mid and high bands add up to `HP(f1)·AP(f2)`, so the low band goes through `AP(f2)` too,
//! and all three add up to `AP(f1)·AP(f2)`. [`Crossover::allpass`] runs the dry signal through
//! the same two allpasses, so dry and wet line up in phase for the Mix knob (ADR 0004).

use std::f32::consts::{PI, SQRT_2};

/// The number of bands.
pub const BANDS: usize = 3;
/// The number of crossover frequencies.
pub const SPLITS: usize = BANDS - 1;
/// The lowest and highest crossover frequency.
pub const MIN_FREQ: f32 = 20.0;
pub const MAX_FREQ: f32 = 16_000.0;
/// The crossover frequencies are kept at least this far apart (half an octave), so the middle
/// band never shrinks to nothing.
pub const MIN_RATIO: f32 = SQRT_2;
/// The highest cutoff, as a fraction of the sample rate, so `tan` stays finite.
const MAX_CUTOFF: f32 = 0.45;
/// Butterworth damping: `k = 1/Q` with `Q = 1/√2`.
const K: f32 = SQRT_2;

/// Keeps the crossover frequencies in range, in order and [`MIN_RATIO`] apart. The lower one
/// gives way when the upper one is at the top of its range.
pub fn spaced(freqs: [f32; SPLITS]) -> [f32; SPLITS] {
    let low = freqs[0].clamp(MIN_FREQ, MAX_FREQ / MIN_RATIO);
    let high = freqs[1].clamp(low * MIN_RATIO, MAX_FREQ);
    [low.min(high / MIN_RATIO), high]
}

/// The precomputed per-sample factors of a Butterworth section at one frequency.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Coefs {
    a1: f32,
    a2: f32,
    a3: f32,
}

impl Coefs {
    pub fn new(freq: f32, sample_rate: f32) -> Self {
        let f = (freq / sample_rate).clamp(1e-6, MAX_CUTOFF);
        let g = (PI * f).tan();
        let a1 = 1.0 / (1.0 + g * (g + K));
        let a2 = g * a1;
        Self { a1, a2, a3: g * a2 }
    }
}

/// What one section outputs for one sample.
#[derive(Clone, Copy, Debug)]
struct Outputs {
    low: f32,
    high: f32,
    all: f32,
}

/// One channel's state for one section: the two integrators.
#[derive(Clone, Copy, Debug, Default)]
struct Section {
    ic1: f32,
    ic2: f32,
}

impl Section {
    #[inline]
    fn process(&mut self, c: &Coefs, v0: f32) -> Outputs {
        let v3 = v0 - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        Outputs { low: v2, high: v0 - K * v1 - v2, all: v0 - 2.0 * K * v1 }
    }

    /// Flushes values too small to hear, so a decaying filter never runs on denormals.
    #[inline]
    fn flush(&mut self) {
        if self.ic1.abs() < 1e-20 {
            self.ic1 = 0.0;
        }
        if self.ic2.abs() < 1e-20 {
            self.ic2 = 0.0;
        }
    }
}

/// One Linkwitz-Riley 4th-order split: a shared first section, then a second low-pass and a
/// second high-pass.
#[derive(Clone, Copy, Debug, Default)]
struct Split {
    first: Section,
    low: Section,
    high: Section,
}

impl Split {
    #[inline]
    fn process(&mut self, c: &Coefs, x: f32) -> (f32, f32) {
        let a = self.first.process(c, x);
        (self.low.process(c, a.low).low, self.high.process(c, a.high).high)
    }

    fn flush(&mut self) {
        self.first.flush();
        self.low.flush();
        self.high.flush();
    }
}

/// One channel of the three-band crossover, with the dry signal's matching allpasses.
#[derive(Clone, Copy, Debug, Default)]
pub struct Channel {
    splits: [Split; SPLITS],
    /// `AP(f2)` on the low band.
    low_allpass: Section,
    /// `AP(f1)` then `AP(f2)` on the dry signal.
    dry_allpass: [Section; SPLITS],
}

impl Channel {
    fn flush(&mut self) {
        for split in &mut self.splits {
            split.flush();
        }
        self.low_allpass.flush();
        for s in &mut self.dry_allpass {
            s.flush();
        }
    }
}

/// The crossover for up to `N` channels.
#[derive(Clone, Debug)]
pub struct Crossover<const N: usize> {
    sample_rate: f32,
    freqs: [f32; SPLITS],
    coefs: [Coefs; SPLITS],
    channels: [Channel; N],
}

impl<const N: usize> Crossover<N> {
    pub fn new(sample_rate: f32, freqs: [f32; SPLITS]) -> Self {
        let mut crossover = Self {
            sample_rate,
            freqs: [0.0; SPLITS],
            coefs: [Coefs::default(); SPLITS],
            channels: [Channel::default(); N],
        };
        crossover.set_freqs(freqs);
        crossover
    }

    /// Moves the crossover frequencies (kept apart by [`spaced`]). Cheap when they don't
    /// change. The TPT structure stays well behaved when they move every sample.
    pub fn set_freqs(&mut self, freqs: [f32; SPLITS]) {
        let freqs = spaced(freqs);
        for i in 0..SPLITS {
            if freqs[i] != self.freqs[i] {
                self.freqs[i] = freqs[i];
                self.coefs[i] = Coefs::new(freqs[i], self.sample_rate);
            }
        }
    }

    /// The crossover frequencies in use, after spacing.
    pub fn freqs(&self) -> [f32; SPLITS] {
        self.freqs
    }

    pub fn reset(&mut self) {
        self.channels = [Channel::default(); N];
    }

    /// Splits one sample of channel `c` into the low, mid and high bands.
    #[inline]
    pub fn split(&mut self, c: usize, x: f32) -> [f32; BANDS] {
        let [c1, c2] = &self.coefs;
        let ch = &mut self.channels[c];
        let (low, rest) = ch.splits[0].process(c1, x);
        let (mid, high) = ch.splits[1].process(c2, rest);
        let low = ch.low_allpass.process(c2, low).all;
        [low, mid, high]
    }

    /// Runs one sample of channel `c`'s dry signal through the same phase shift as the bands'
    /// sum, so the two can be mixed without comb filtering.
    #[inline]
    pub fn allpass(&mut self, c: usize, x: f32) -> f32 {
        let ch = &mut self.channels[c];
        let y = ch.dry_allpass[0].process(&self.coefs[0], x).all;
        ch.dry_allpass[1].process(&self.coefs[1], y).all
    }

    /// Flushes denormals from every filter. Call once per block.
    pub fn flush(&mut self) {
        for ch in &mut self.channels {
            ch.flush();
        }
    }
}

/// The magnitude in dB of band `band`'s filters at `freq`, from the analog prototype (the
/// digital response is the same with the frequency prewarped, so this is what the editor
/// draws).
pub fn band_response_db(band: usize, freqs: [f32; SPLITS], freq: f32, sample_rate: f32) -> f32 {
    let w = |f: f32| (PI * (f / sample_rate).clamp(1e-6, MAX_CUTOFF)).tan();
    let s = |fc: f32| w(freq) / w(fc);
    // A Butterworth section's power response is 1 / (1 + Ω⁴), and an LR4 filter is two of them
    // in series, so that is the LR4 filter's magnitude. The allpasses don't change it.
    let lp = |fc: f32| {
        let o = s(fc);
        1.0 / (1.0 + o.powi(4))
    };
    let hp = |fc: f32| {
        let o = s(fc);
        o.powi(4) / (1.0 + o.powi(4))
    };
    let [f1, f2] = spaced(freqs);
    let magnitude = match band {
        0 => lp(f1),
        1 => hp(f1) * lp(f2),
        _ => hp(f1) * hp(f2),
    };
    20.0 * magnitude.max(1e-10).log10()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn sine(freq: f32, rate: f32, n: usize) -> impl Iterator<Item = f32> {
        (0..n).map(move |i| (TAU * freq * i as f32 / rate).sin())
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn spacing_keeps_the_frequencies_apart() {
        assert_eq!(spaced([100.0, 2_000.0]), [100.0, 2_000.0]);
        let [a, b] = spaced([1_000.0, 1_100.0]);
        assert_eq!(a, 1_000.0);
        assert!((b / a - MIN_RATIO).abs() < 1e-4);
        let [a, b] = spaced([5_000.0, 500.0]);
        assert!(b / a >= MIN_RATIO - 1e-4, "{a} {b}");
        let [a, b] = spaced([20_000.0, 20_000.0]);
        assert_eq!(b, MAX_FREQ);
        assert!((b / a - MIN_RATIO).abs() < 1e-3);
        let [a, _] = spaced([1.0, 30.0]);
        assert_eq!(a, MIN_FREQ);
    }

    /// The sum of the bands is the dry signal through the two allpasses, sample for sample, and
    /// so flat in magnitude, at every sample rate and frequency.
    #[test]
    fn bands_sum_to_the_allpassed_input() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            for freqs in [[120.0, 2_500.0], [80.0, 113.2], [1_000.0, 12_000.0]] {
                let mut x = Crossover::<1>::new(rate, freqs);
                let mut worst = 0.0f32;
                for (i, v) in sine(1.0, rate, 1).chain((1..20_000).map(|i| ((i * 7_919) % 1_000) as f32 / 500.0 - 1.0)).enumerate() {
                    let sum: f32 = x.split(0, v).iter().sum();
                    let dry = x.allpass(0, v);
                    if i > 10 {
                        worst = worst.max((sum - dry).abs());
                    }
                }
                assert!(worst < 1e-4, "{rate} Hz {freqs:?}: {worst}");
            }
        }
    }

    #[test]
    fn the_sum_is_flat_in_magnitude() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let mut worst = 0.0f32;
            for freq in [30.0, 60.0, 120.0, 200.0, 500.0, 1_000.0, 2_500.0, 5_000.0, 10_000.0, 18_000.0] {
                let mut x = Crossover::<1>::new(rate, [120.0, 2_500.0]);
                let n = rate as usize;
                let input: Vec<f32> = sine(freq, rate, n).collect();
                let out: Vec<f32> = input.iter().map(|&v| x.split(0, v).iter().sum()).collect();
                let tail = n / 2;
                let db = 20.0 * (rms(&out[tail..]) / rms(&input[tail..])).log10();
                worst = worst.max(db.abs());
            }
            assert!(worst < 0.1, "{rate} Hz: {worst} dB");
        }
    }

    #[test]
    fn each_band_passes_its_own_range() {
        let rate = 48_000.0;
        let level = |band: usize, freq: f32| {
            let mut x = Crossover::<1>::new(rate, [200.0, 2_000.0]);
            let out: Vec<f32> = sine(freq, rate, 48_000).map(|v| x.split(0, v)[band]).collect();
            20.0 * (rms(&out[24_000..]) * SQRT_2).log10()
        };
        // In its band, about 0 dB; two octaves or more outside, well down.
        assert!(level(0, 50.0).abs() < 0.2);
        assert!(level(1, 630.0).abs() < 0.5);
        assert!(level(2, 8_000.0).abs() < 0.2);
        assert!(level(0, 2_000.0) < -40.0);
        assert!(level(2, 200.0) < -40.0);
        assert!(level(1, 30.0) < -30.0);
        assert!(level(1, 15_000.0) < -30.0);
        // At a crossover, both neighbours are 6 dB down (Linkwitz-Riley).
        assert!((level(0, 200.0) + 6.02).abs() < 0.3, "{}", level(0, 200.0));
        assert!((level(2, 2_000.0) + 6.02).abs() < 0.3, "{}", level(2, 2_000.0));
    }

    #[test]
    fn the_drawn_response_matches_the_filters() {
        let rate = 48_000.0;
        let freqs = [200.0, 2_000.0];
        for band in 0..BANDS {
            for freq in [50.0, 200.0, 630.0, 2_000.0, 8_000.0] {
                let mut x = Crossover::<1>::new(rate, freqs);
                let out: Vec<f32> = sine(freq, rate, 48_000).map(|v| x.split(0, v)[band]).collect();
                let measured = 20.0 * (rms(&out[24_000..]) * SQRT_2).log10();
                let drawn = band_response_db(band, freqs, freq, rate);
                if drawn > -40.0 {
                    assert!((measured - drawn).abs() < 0.2, "band {band} at {freq}: {measured} vs {drawn}");
                }
            }
        }
    }

    #[test]
    fn moving_the_crossover_keeps_the_sum_coherent() {
        let rate = 48_000.0;
        let mut x = Crossover::<1>::new(rate, [100.0, 1_000.0]);
        let mut worst = 0.0f32;
        for (i, v) in sine(440.0, rate, 48_000).enumerate() {
            let t = i as f32 / 48_000.0;
            x.set_freqs([100.0 + 400.0 * t, 1_000.0 + 3_000.0 * t]);
            let sum: f32 = x.split(0, v).iter().sum();
            let dry = x.allpass(0, v);
            assert!(sum.is_finite());
            worst = worst.max((sum - dry).abs());
        }
        // Not exact while moving (the sections' states were built at other frequencies), but
        // close: no clicks.
        assert!(worst < 0.05, "{worst}");
    }

    #[test]
    fn silence_after_signal_flushes_to_zero() {
        let mut x = Crossover::<1>::new(48_000.0, [120.0, 2_500.0]);
        for v in sine(50.0, 48_000.0, 4_800) {
            x.split(0, v);
            x.allpass(0, v);
        }
        for block in 0..2_000 {
            for _ in 0..64 {
                for b in x.split(0, 0.0) {
                    assert!(b == 0.0 || b.is_normal(), "block {block}: {b}");
                }
                let d = x.allpass(0, 0.0);
                assert!(d == 0.0 || d.is_normal());
            }
            x.flush();
        }
        assert_eq!(x.split(0, 0.0), [0.0; BANDS]);
    }
}
