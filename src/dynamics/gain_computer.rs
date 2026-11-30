//! The gain computer: the compressor's static curve, from an input level to an output level.

/// A downward compressor's curve above a threshold, with a soft knee.
///
/// Below the knee the level passes unchanged. Above it the level rises by `1 / ratio` dB per dB.
/// Across the knee, which is `knee_db` wide and centred on the threshold, a quadratic joins the
/// two lines smoothly (Giannoulis, Massberg and Reiss, "Digital Dynamic Range Compressor
/// Design", JAES 2012).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GainComputer {
    pub threshold_db: f32,
    /// `f32::INFINITY` for a limiter-like ∞:1.
    pub ratio: f32,
    pub knee_db: f32,
}

impl GainComputer {
    /// How many dB the output rises per dB of input above the threshold.
    pub fn slope(&self) -> f32 {
        if self.ratio.is_infinite() {
            0.0
        } else {
            1.0 / self.ratio.max(1.0)
        }
    }

    /// The output level for an input level, both in dB.
    pub fn output_level(&self, input_db: f32) -> f32 {
        let over = input_db - self.threshold_db;
        let half_knee = self.knee_db.max(0.0) / 2.0;
        let slope = self.slope();
        if over <= -half_knee {
            input_db
        } else if over < half_knee {
            let x = over + half_knee;
            input_db + (slope - 1.0) * x * x / (2.0 * self.knee_db)
        } else {
            self.threshold_db + over * slope
        }
    }

    /// The gain change the curve calls for at an input level, in dB. Zero or negative.
    pub fn gain_reduction(&self, input_db: f32) -> f32 {
        (self.output_level(input_db) - input_db).min(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The textbook formula, written out separately from the implementation.
    fn formula(x: f32, t: f32, r: f32, w: f32) -> f32 {
        let inv_r = if r.is_infinite() { 0.0 } else { 1.0 / r };
        if 2.0 * (x - t) < -w || (w == 0.0 && x <= t) {
            x
        } else if w > 0.0 && 2.0 * (x - t).abs() <= w {
            x + (inv_r - 1.0) * (x - t + w / 2.0).powi(2) / (2.0 * w)
        } else {
            t + (x - t) * inv_r
        }
    }

    #[test]
    fn static_curve_matches_the_formula() {
        for &(t, r, w) in &[
            (-20.0, 4.0, 0.0),
            (-20.0, 4.0, 10.0),
            (-30.0, 2.0, 6.0),
            (-10.0, f32::INFINITY, 0.0),
            (-10.0, f32::INFINITY, 12.0),
            (-40.0, 1.0, 6.0),
        ] {
            let gc = GainComputer { threshold_db: t, ratio: r, knee_db: w };
            for i in 0..=1200 {
                let x = -100.0 + i as f32 * 0.1;
                let (got, want) = (gc.output_level(x), formula(x, t, r, w));
                assert!((got - want).abs() < 1e-3, "T {t} R {r} W {w} at {x}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn hard_knee_points() {
        let gc = GainComputer { threshold_db: -20.0, ratio: 4.0, knee_db: 0.0 };
        assert_eq!(gc.output_level(-30.0), -30.0);
        assert_eq!(gc.output_level(-20.0), -20.0);
        assert_eq!(gc.output_level(0.0), -15.0);
        assert_eq!(gc.gain_reduction(0.0), -15.0);
        let limit = GainComputer { ratio: f32::INFINITY, ..gc };
        assert_eq!(limit.output_level(0.0), -20.0);
    }

    #[test]
    fn soft_knee_is_continuous_and_monotonic() {
        let gc = GainComputer { threshold_db: -20.0, ratio: 8.0, knee_db: 12.0 };
        let mut last = gc.output_level(-60.0);
        for i in 1..=6000 {
            let x = -60.0 + i as f32 * 0.01;
            let y = gc.output_level(x);
            assert!(y >= last - 1e-5 && y - last < 0.011, "jump at {x}");
            last = y;
        }
    }
}
