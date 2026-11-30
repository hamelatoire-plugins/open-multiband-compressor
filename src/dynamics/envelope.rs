//! Attack and release: how fast the gain reduction follows the gain computer.
//!
//! The envelope smooths the gain reduction itself, in dB, after the gain computer (the
//! "smooth, decoupled" design in ADR 0003). A time constant `τ` here means a step reaches
//! `1 - 1/e`, about 63 %, of the way to its target after `τ`.

/// The one-pole coefficient for a time constant, at a sample rate. Zero for no smoothing.
pub fn coefficient(time_ms: f32, sample_rate: f32) -> f32 {
    if time_ms <= 0.0 {
        0.0
    } else {
        (-1.0 / (time_ms * 0.001 * sample_rate)).exp()
    }
}

/// Auto release's fast stage, which recovers from short peaks.
pub const AUTO_FAST_RELEASE_MS: f32 = 50.0;
/// Auto release's slow stage: how slowly it builds up under sustained gain reduction...
pub const AUTO_SLOW_ATTACK_MS: f32 = 400.0;
/// ...and how slowly it lets go of it.
pub const AUTO_SLOW_RELEASE_MS: f32 = 1_500.0;

/// Smooths one channel's gain reduction (in dB, zero or negative).
///
/// It moves toward more reduction with the attack time and back toward none with the release
/// time. With auto release, a second, slow stage follows the first one: short peaks barely
/// move it, so they recover in [`AUTO_FAST_RELEASE_MS`], while gain reduction that lasts builds
/// it up, so it lets go over [`AUTO_SLOW_RELEASE_MS`] without pumping.
#[derive(Debug, Clone)]
pub struct Ballistics {
    sample_rate: f32,
    attack: f32,
    release: f32,
    auto_release: bool,
    auto_fast_release: f32,
    auto_slow_attack: f32,
    auto_slow_release: f32,
    /// The gain reduction so far, in dB.
    fast: f32,
    /// Auto release's slow stage, in dB.
    slow: f32,
}

impl Ballistics {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate,
            attack: 0.0,
            release: 0.0,
            auto_release: false,
            auto_fast_release: coefficient(AUTO_FAST_RELEASE_MS, sample_rate),
            auto_slow_attack: coefficient(AUTO_SLOW_ATTACK_MS, sample_rate),
            auto_slow_release: coefficient(AUTO_SLOW_RELEASE_MS, sample_rate),
            fast: 0.0,
            slow: 0.0,
        }
    }

    pub fn set_times(&mut self, attack_ms: f32, release_ms: f32, auto_release: bool) {
        self.attack = coefficient(attack_ms, self.sample_rate);
        self.release = coefficient(release_ms, self.sample_rate);
        self.auto_release = auto_release;
    }

    pub fn reset(&mut self) {
        self.fast = 0.0;
        self.slow = 0.0;
    }

    /// Flushes values too small to matter, so a release that has nearly finished never runs on
    /// denormals.
    pub fn flush(&mut self) {
        if self.fast.abs() < 1e-20 {
            self.fast = 0.0;
        }
        if self.slow.abs() < 1e-20 {
            self.slow = 0.0;
        }
    }

    /// Follows the gain reduction the gain computer asks for, and returns the smoothed one.
    pub fn process(&mut self, target_db: f32) -> f32 {
        if !self.auto_release {
            let c = if target_db < self.fast { self.attack } else { self.release };
            self.fast = target_db + c * (self.fast - target_db);
            return self.fast;
        }
        let c = if target_db < self.fast { self.attack } else { self.auto_fast_release };
        self.fast = target_db + c * (self.fast - target_db);
        let c = if self.fast < self.slow { self.auto_slow_attack } else { self.auto_slow_release };
        self.slow = self.fast + c * (self.slow - self.fast);
        self.fast.min(self.slow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn samples(ms: f32) -> usize {
        (ms * 0.001 * RATE).round() as usize
    }

    #[test]
    fn attack_reaches_63_percent_after_the_attack_time() {
        for attack in [1.0, 10.0, 80.0] {
            let mut env = Ballistics::new(RATE);
            env.set_times(attack, 500.0, false);
            let mut y = 0.0;
            for _ in 0..samples(attack) {
                y = env.process(-20.0);
            }
            let reached = y / -20.0;
            assert!((reached - (1.0 - (-1f32).exp())).abs() < 0.01, "attack {attack}: {reached}");
        }
    }

    #[test]
    fn release_recovers_63_percent_after_the_release_time() {
        for release in [20.0, 150.0, 1000.0] {
            let mut env = Ballistics::new(RATE);
            env.set_times(0.0, release, false);
            assert_eq!(env.process(-20.0), -20.0, "zero attack jumps");
            let mut y = 0.0;
            for _ in 0..samples(release) {
                y = env.process(0.0);
            }
            let recovered = 1.0 - y / -20.0;
            assert!((recovered - (1.0 - (-1f32).exp())).abs() < 0.01, "release {release}: {recovered}");
        }
    }

    #[test]
    fn auto_release_is_fast_after_a_peak_and_slow_after_sustained_reduction() {
        // Time for the reduction to recover to -2 dB after `hold_ms` of -10 dB.
        let recovery_ms = |hold_ms: f32| {
            let mut env = Ballistics::new(RATE);
            env.set_times(0.0, 0.0, true);
            for _ in 0..samples(hold_ms) {
                env.process(-10.0);
            }
            let mut n = 0;
            while env.process(0.0) < -2.0 {
                n += 1;
            }
            n as f32 / RATE * 1000.0
        };
        let after_peak = recovery_ms(2.0);
        let after_sustain = recovery_ms(3_000.0);
        assert!(after_peak < 100.0, "{after_peak}");
        assert!(after_sustain > 1_000.0, "{after_sustain}");
    }
}
