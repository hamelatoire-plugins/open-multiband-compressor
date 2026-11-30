//! The level detector: how loud the sidechain is, in decibels.

use super::{power_to_db, FLOOR_DB};

/// How the detector measures the level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Detection {
    /// Each sample's own level. Catches every peak, so it reacts to transients.
    Peak,
    /// The root mean square over [`RMS_WINDOW_MS`]. Follows loudness rather than peaks, so it
    /// is gentler on drums and smoother on a mix.
    Rms,
}

/// The time constant of the RMS detector's running mean square.
pub const RMS_WINDOW_MS: f32 = 10.0;

/// Measures one channel's level, sample by sample.
#[derive(Debug, Clone)]
pub struct LevelDetector {
    mode: Detection,
    /// The running mean square, for [`Detection::Rms`].
    mean_square: f32,
    /// The one-pole coefficient of the running mean square.
    coefficient: f32,
}

impl LevelDetector {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            mode: Detection::Peak,
            mean_square: 0.0,
            coefficient: super::envelope::coefficient(RMS_WINDOW_MS, sample_rate),
        }
    }

    pub fn set_mode(&mut self, mode: Detection) {
        self.mode = mode;
    }

    pub fn reset(&mut self) {
        self.mean_square = 0.0;
    }

    /// The level of the next sample, in dB.
    pub fn process(&mut self, x: f32) -> f32 {
        let power = x * x;
        // Keep the mean square running in peak mode too, so switching to RMS doesn't start
        // from silence.
        self.mean_square = power + self.coefficient * (self.mean_square - power);
        match self.mode {
            Detection::Peak => power_to_db(power),
            Detection::Rms => power_to_db(self.mean_square),
        }
    }
}

/// Links the channels' levels: at `amount` 0 each channel keeps its own level, at 1 every
/// channel takes the loudest one, so they all get the same gain reduction and the stereo image
/// holds still. In between, the levels are blended in dB.
pub fn link(levels: &mut [f32], amount: f32) {
    let loudest = levels.iter().copied().fold(FLOOR_DB, f32::max);
    for level in levels {
        *level += (loudest - *level) * amount;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn settle(detector: &mut LevelDetector, amplitude: f32) -> f32 {
        let mut level = FLOOR_DB;
        for i in 0..48_000 {
            level = detector.process(amplitude * (TAU * 1_000.0 * i as f32 / 48_000.0).sin());
        }
        // The last cycle's highest reading.
        for i in 48_000..48_048 {
            level = level.max(detector.process(amplitude * (TAU * 1_000.0 * i as f32 / 48_000.0).sin()));
        }
        level
    }

    #[test]
    fn peak_reads_the_sine_peak() {
        let mut detector = LevelDetector::new(48_000.0);
        let level = settle(&mut detector, 0.5);
        assert!((level + 6.02).abs() < 0.05, "{level}");
    }

    #[test]
    fn rms_reads_three_decibels_under_the_peak_of_a_sine() {
        let mut detector = LevelDetector::new(48_000.0);
        detector.set_mode(Detection::Rms);
        let level = settle(&mut detector, 1.0);
        // A sine's RMS is 1/√2 of its peak, with a little ripple from the 10 ms window.
        assert!((level + 3.01).abs() < 0.3, "{level}");
    }

    #[test]
    fn links_levels() {
        let mut levels = [-10.0, -30.0];
        link(&mut levels, 0.0);
        assert_eq!(levels, [-10.0, -30.0]);
        link(&mut levels, 0.5);
        assert_eq!(levels, [-10.0, -20.0]);
        link(&mut levels, 1.0);
        assert_eq!(levels, [-10.0, -10.0]);
    }
}
