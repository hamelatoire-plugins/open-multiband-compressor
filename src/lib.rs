use nice_plug::prelude::*;
use nice_plug_egui::EguiEditorState;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

pub mod crossover;
pub mod display;
pub mod dynamics;
mod editor;
pub mod multiband;
pub mod presets;
pub mod spectrum;
pub mod user_presets;

use crossover::{BANDS, MAX_FREQ, MIN_FREQ, SPLITS};
use dynamics::detector::Detection;
use dynamics::gain_computer::GainComputer;
use dynamics::{gain_to_db, FLOOR_DB};
use multiband::{BandSettings, MultibandCompressor, Settings, MAX_CHANNELS};
use spectrum::SpectrumAnalyzer;

/// Ratio values at or above this are ∞:1.
pub const RATIO_INFINITE: f32 = 40.0;
/// The analyzer's averaging time constant, in seconds.
const ANALYZER_AVERAGING: f32 = 0.25;
/// The bands' names, low to high.
pub const BAND_NAMES: [&str; BANDS] = ["Low", "Mid", "High"];

/// The latest spectra before and after the compressor, copied out of the audio thread for the
/// editor.
#[derive(Default)]
pub struct SpectrumFrame {
    /// Averaged power per bin, where 1.0 is a full-scale sine. Sized when the plugin
    /// activates; only `..bins` is in use.
    pub pre: Vec<f32>,
    pub post: Vec<f32>,
    pub bins: usize,
    pub bin_hz: f32,
    pub generation: u64,
}

/// What the audio thread hands to the editor. Levels are in dB.
pub struct Shared {
    /// The peak of each input and output channel since the editor last read it. The editor
    /// swaps them back to the floor, so peaks between frames aren't lost.
    pub input_peak: [AtomicF32; MAX_CHANNELS],
    pub output_peak: [AtomicF32; MAX_CHANNELS],
    /// Each band's deepest gain reduction since the editor last read it.
    pub gain_reduction: [AtomicF32; BANDS],
    pub channels: AtomicUsize,
    pub sample_rate: AtomicF32,
    /// The audio thread only ever `try_lock`s this and skips a frame if the editor holds it.
    pub spectrum: Mutex<SpectrumFrame>,
    pub generation: AtomicU64,
}

impl Default for Shared {
    fn default() -> Self {
        let floor = || AtomicF32::new(FLOOR_DB);
        Self {
            input_peak: [floor(), floor()],
            output_peak: [floor(), floor()],
            gain_reduction: std::array::from_fn(|_| AtomicF32::new(0.0)),
            channels: AtomicUsize::new(2),
            sample_rate: AtomicF32::new(48_000.0),
            spectrum: Mutex::new(SpectrumFrame::default()),
            generation: AtomicU64::new(0),
        }
    }
}

fn store_max(atomic: &AtomicF32, value: f32) {
    if value > atomic.load(Ordering::Relaxed) {
        atomic.store(value, Ordering::Relaxed);
    }
}

fn store_min(atomic: &AtomicF32, value: f32) {
    if value < atomic.load(Ordering::Relaxed) {
        atomic.store(value, Ordering::Relaxed);
    }
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionParam {
    #[id = "peak"]
    #[name = "Peak"]
    Peak,
    #[id = "rms"]
    #[name = "RMS"]
    Rms,
}

/// One band's compressor. Hosts see the ids with `_1`, `_2` or `_3` appended, low to high.
#[derive(Params)]
pub struct BandParams {
    #[id = "threshold"]
    pub threshold: FloatParam,
    /// 1:1 up to [`RATIO_INFINITE`], which is ∞:1.
    #[id = "ratio"]
    pub ratio: FloatParam,
    #[id = "knee"]
    pub knee: FloatParam,
    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "release"]
    pub release: FloatParam,
    #[id = "makeup"]
    pub makeup: FloatParam,
    #[id = "solo"]
    pub solo: BoolParam,
    #[id = "mute"]
    pub mute: BoolParam,
    #[id = "bypass"]
    pub bypass: BoolParam,
}

fn milliseconds(name: String, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_unit(" ms")
        .with_value_to_string(Arc::new(|v| if v < 10.0 { format!("{v:.2}") } else if v < 100.0 { format!("{v:.1}") } else { format!("{v:.0}") }))
}

fn decibels(name: impl Into<String>, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min, max })
        .with_smoother(SmoothingStyle::Linear(20.0))
        .with_step_size(0.1)
        .with_unit(" dB")
}

fn percent(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_smoother(SmoothingStyle::Linear(30.0))
        .with_unit("%")
        .with_value_to_string(formatters::v2s_f32_percentage(0))
        .with_string_to_value(formatters::s2v_f32_percentage())
}

/// "4.0:1", or "∞:1" at the top of the range.
pub fn ratio_to_string(ratio: f32) -> String {
    if ratio >= RATIO_INFINITE {
        "∞:1".to_owned()
    } else if ratio < 10.0 {
        format!("{ratio:.1}:1")
    } else {
        format!("{ratio:.0}:1")
    }
}

fn string_to_ratio(text: &str) -> Option<f32> {
    let text = text.trim().trim_end_matches(":1").trim();
    if matches!(text, "∞" | "inf" | "Inf") {
        Some(RATIO_INFINITE)
    } else {
        text.parse().ok()
    }
}

/// The ratio a parameter value means: the top of the range is ∞.
pub fn ratio_value(param: f32) -> f32 {
    if param >= RATIO_INFINITE {
        f32::INFINITY
    } else {
        param
    }
}

/// "120 Hz" or "2.50 kHz".
pub fn hz_to_string(hz: f32) -> String {
    if hz >= 1000.0 {
        format!("{:.2} kHz", hz / 1000.0)
    } else {
        format!("{hz:.0} Hz")
    }
}

fn string_to_hz(text: &str) -> Option<f32> {
    let text = text.trim().to_lowercase();
    if let Some(k) = text.strip_suffix("khz").or_else(|| text.strip_suffix('k')) {
        k.trim().parse::<f32>().ok().map(|v| v * 1000.0)
    } else {
        text.trim_end_matches("hz").trim().parse().ok()
    }
}

impl BandParams {
    fn new(index: usize) -> Self {
        let defaults = Settings::default().bands[index];
        let name = BAND_NAMES[index];
        Self {
            threshold: decibels(format!("{name} Threshold"), defaults.curve.threshold_db, -60.0, 0.0),
            ratio: FloatParam::new(
                format!("{name} Ratio"),
                defaults.curve.ratio,
                FloatRange::Skewed { min: 1.0, max: RATIO_INFINITE, factor: FloatRange::skew_factor(-2.0) },
            )
            .with_step_size(0.1)
            .with_value_to_string(Arc::new(ratio_to_string))
            .with_string_to_value(Arc::new(string_to_ratio)),
            knee: FloatParam::new(format!("{name} Knee"), defaults.curve.knee_db, FloatRange::Linear { min: 0.0, max: 24.0 })
                .with_step_size(0.1)
                .with_unit(" dB"),
            attack: milliseconds(format!("{name} Attack"), defaults.attack_ms, 0.05, 250.0),
            release: milliseconds(format!("{name} Release"), defaults.release_ms, 5.0, 2_500.0),
            makeup: decibels(format!("{name} Makeup"), 0.0, -12.0, 24.0),
            solo: BoolParam::new(format!("{name} Solo"), false),
            mute: BoolParam::new(format!("{name} Mute"), false),
            bypass: BoolParam::new(format!("{name} Bypass"), false),
        }
    }

    /// The static curve the knobs set, without smoothing.
    pub fn curve(&self) -> GainComputer {
        GainComputer {
            threshold_db: self.threshold.value(),
            ratio: ratio_value(self.ratio.value()),
            knee_db: self.knee.value(),
        }
    }

    fn next_settings(&self) -> BandSettings {
        BandSettings {
            curve: GainComputer {
                threshold_db: self.threshold.smoothed.next(),
                ratio: ratio_value(self.ratio.value()),
                knee_db: self.knee.value(),
            },
            attack_ms: self.attack.value(),
            release_ms: self.release.value(),
            makeup_db: self.makeup.smoothed.next(),
            solo: self.solo.value(),
            mute: self.mute.value(),
            bypass: self.bypass.value(),
        }
    }
}

fn crossover_param(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min: MIN_FREQ, max: MAX_FREQ, factor: FloatRange::skew_factor(-2.2) })
        .with_smoother(SmoothingStyle::Logarithmic(30.0))
        .with_step_size(1.0)
        .with_unit("")
        .with_value_to_string(Arc::new(hz_to_string))
        .with_string_to_value(Arc::new(string_to_hz))
}

#[derive(Params)]
pub struct MultibandParams {
    /// Whether the editor shows every control or only the main ones. Saved with the session,
    /// not a parameter, so hosts don't offer it for automation.
    #[persist = "advanced_view"]
    pub advanced_view: Arc<AtomicBool>,
    /// Between the low and mid bands.
    #[id = "xover_low"]
    pub crossover_low: FloatParam,
    /// Between the mid and high bands.
    #[id = "xover_high"]
    pub crossover_high: FloatParam,
    #[nested(array, group = "Band")]
    pub bands: [BandParams; BANDS],
    #[id = "detection"]
    pub detection: EnumParam<DetectionParam>,
    #[id = "input"]
    pub input: FloatParam,
    #[id = "output"]
    pub output: FloatParam,
    /// The compressed sound over the dry one, for parallel compression.
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "link"]
    pub link: FloatParam,
    /// The user preset last applied from the menu (ADR 0016), kept with the session.
    #[persist = "user-preset"]
    pub user_preset: Arc<RwLock<String>>,
}

impl Default for MultibandParams {
    fn default() -> Self {
        let defaults = Settings::default();
        Self {
            advanced_view: Arc::new(AtomicBool::new(false)),
            crossover_low: crossover_param("Low/Mid Crossover", defaults.crossovers[0]),
            crossover_high: crossover_param("Mid/High Crossover", defaults.crossovers[1]),
            bands: std::array::from_fn(BandParams::new),
            detection: EnumParam::new("Detection", DetectionParam::Peak),
            input: decibels("Input Gain", 0.0, -24.0, 24.0),
            output: decibels("Output Gain", 0.0, -24.0, 24.0),
            mix: percent("Mix", 1.0),
            link: percent("Stereo Link", 1.0),
            user_preset: Arc::new(RwLock::new(String::new())),
        }
    }
}

impl MultibandParams {
    /// The names of the controls only the advanced view shows that are away from their
    /// defaults in any band, so the simple view can say that something it hides is shaping
    /// the sound.
    pub fn hidden_changes(&self) -> Vec<&'static str> {
        fn changed<P: Param>(param: &P) -> bool {
            param.unmodulated_normalized_value() != param.default_normalized_value()
        }
        let any = |f: fn(&BandParams) -> bool| self.bands.iter().any(f);
        [
            ("Attack", any(|b| changed(&b.attack))),
            ("Release", any(|b| changed(&b.release))),
            ("Knee", any(|b| changed(&b.knee))),
            ("Detection", changed(&self.detection)),
            ("Stereo link", changed(&self.link)),
            ("Input", changed(&self.input)),
        ]
        .into_iter()
        .filter_map(|(name, changed)| changed.then_some(name))
        .collect()
    }

    /// The crossover frequencies the knobs set, without smoothing.
    pub fn crossovers(&self) -> [f32; SPLITS] {
        crossover::spaced([self.crossover_low.value(), self.crossover_high.value()])
    }

    /// The settings for the next sample, with the smoothed values advanced by one.
    fn next_settings(&self) -> Settings {
        Settings {
            crossovers: [self.crossover_low.smoothed.next(), self.crossover_high.smoothed.next()],
            bands: std::array::from_fn(|i| self.bands[i].next_settings()),
            detection: match self.detection.value() {
                DetectionParam::Peak => Detection::Peak,
                DetectionParam::Rms => Detection::Rms,
            },
            input_db: self.input.smoothed.next(),
            output_db: self.output.smoothed.next(),
            mix: self.mix.smoothed.next(),
            link: self.link.smoothed.next(),
        }
    }
}

pub struct OpenMultibandCompressor {
    params: Arc<MultibandParams>,
    editor_state: Arc<EguiEditorState>,
    shared: Arc<Shared>,
    /// Created in `activate()`, once the sample rate is known.
    compressor: Option<MultibandCompressor>,
    pre: Option<SpectrumAnalyzer>,
    post: Option<SpectrumAnalyzer>,
}

impl Default for OpenMultibandCompressor {
    fn default() -> Self {
        Self {
            params: Arc::new(MultibandParams::default()),
            editor_state: editor::default_state(),
            shared: Arc::new(Shared::default()),
            compressor: None,
            pre: None,
            post: None,
        }
    }
}

impl OpenMultibandCompressor {
    /// Copies the latest spectra out for the editor, unless it's reading them right now.
    fn publish_spectrum(&self) {
        let (Some(pre), Some(post)) = (self.pre.as_ref(), self.post.as_ref()) else {
            return;
        };
        if let Ok(mut frame) = self.shared.spectrum.try_lock() {
            let bins = post.bins();
            if frame.post.len() >= bins && frame.pre.len() >= bins {
                frame.pre[..bins].copy_from_slice(pre.averaged());
                frame.post[..bins].copy_from_slice(post.averaged());
                frame.bins = bins;
                frame.bin_hz = post.bin_hz();
                frame.generation = self.shared.generation.fetch_add(1, Ordering::Relaxed) + 1;
            }
        }
    }
}

const fn layout(channels: u32) -> AudioIOLayout {
    AudioIOLayout {
        main_input_channels: NonZeroU32::new(channels),
        main_output_channels: NonZeroU32::new(channels),
        names: PortNames {
            layout: None,
            main_input: Some("Input"),
            main_output: Some("Output"),
            aux_inputs: &[],
            aux_outputs: &[],
        },
        ..AudioIOLayout::const_default()
    }
}

impl Plugin for OpenMultibandCompressor {
    const NAME: &'static str = "Open Multiband Compressor";
    const VENDOR: &'static str = "hamelatoire";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[layout(2), layout(1)];

    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type Editor = editor::Editor;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        editor::create(self.editor_state.clone(), self.params.clone(), self.shared.clone())
    }

    fn activate(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        _context: &mut impl ActivateContext<Self>,
    ) -> bool {
        let sample_rate = buffer_config.sample_rate;
        self.shared.sample_rate.store(sample_rate, Ordering::Relaxed);
        let mut compressor = MultibandCompressor::new(sample_rate);
        compressor.set(&self.params.next_settings());
        self.compressor = Some(compressor);
        let pre = SpectrumAnalyzer::new(sample_rate);
        {
            let mut frame = self.shared.spectrum.lock().unwrap_or_else(|e| e.into_inner());
            frame.pre = vec![spectrum::POWER_FLOOR; pre.max_bins()];
            frame.post = frame.pre.clone();
            frame.bins = 0;
            frame.bin_hz = pre.bin_hz();
        }
        self.pre = Some(pre);
        self.post = Some(SpectrumAnalyzer::new(sample_rate));
        let channels = audio_io_layout.main_output_channels.map_or(2, |c| c.get() as usize);
        self.shared.channels.store(channels.min(MAX_CHANNELS), Ordering::Relaxed);
        true
    }

    fn reset(&mut self) {
        if let Some(compressor) = self.compressor.as_mut() {
            compressor.reset();
        }
        for analyzer in [self.pre.as_mut(), self.post.as_mut()].into_iter().flatten() {
            analyzer.reset();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let Some(mut compressor) = self.compressor.take() else {
            return ProcessStatus::Normal;
        };
        let params = self.params.clone();
        let shared = self.shared.clone();
        let analyze = self.editor_state.is_open();

        let mut input = [0.0; MAX_CHANNELS];
        let mut output = [0.0; MAX_CHANNELS];
        let mut in_peak = [0.0f32; MAX_CHANNELS];
        let mut out_peak = [0.0f32; MAX_CHANNELS];
        let mut deepest = [0.0f32; BANDS];
        let mut measured = false;
        for mut samples in buffer.iter_samples() {
            compressor.set(&params.next_settings());
            let channels = samples.len().min(MAX_CHANNELS);
            for c in 0..channels {
                input[c] = samples.get_mut(c).copied().unwrap_or(0.0);
                in_peak[c] = in_peak[c].max(input[c].abs());
            }
            let frame = compressor.process(&input[..channels], &mut output[..channels]);
            for c in 0..channels {
                if let Some(sample) = samples.get_mut(c) {
                    *sample = output[c];
                }
                out_peak[c] = out_peak[c].max(output[c].abs());
            }
            for (d, r) in deepest.iter_mut().zip(frame.gain_reduction_db) {
                *d = d.min(r);
            }

            if analyze {
                let n = channels.max(1) as f32;
                let pre: f32 = input[..channels].iter().sum::<f32>() / n;
                let post: f32 = output[..channels].iter().sum::<f32>() / n;
                measured |= self.pre.as_mut().is_some_and(|a| a.push(pre, ANALYZER_AVERAGING));
                let _ = self.post.as_mut().map(|a| a.push(post, ANALYZER_AVERAGING));
            }
        }
        compressor.flush();
        self.compressor = Some(compressor);
        if measured {
            self.publish_spectrum();
        }

        for c in 0..MAX_CHANNELS {
            store_max(&shared.input_peak[c], gain_to_db(in_peak[c]));
            store_max(&shared.output_peak[c], gain_to_db(out_peak[c]));
        }
        for (atomic, &d) in shared.gain_reduction.iter().zip(&deepest) {
            store_min(atomic, d);
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for OpenMultibandCompressor {
    const CLAP_ID: &'static str = "com.hamelatoire.multiband-compressor";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("A three-band compressor with phase-coherent Linkwitz-Riley crossovers");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Compressor,
        ClapFeature::Mono,
        ClapFeature::Stereo,
    ];
}

impl Vst3Plugin for OpenMultibandCompressor {
    const VST3_CLASS_ID: [u8; 16] = *b"HamelatoireMbcmp";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] =
        &[Vst3SubCategory::Fx, Vst3SubCategory::Dynamics];
}

nice_export_clap!(OpenMultibandCompressor);
nice_export_vst3!(OpenMultibandCompressor);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trips() {
        assert_eq!(ratio_to_string(4.0), "4.0:1");
        assert_eq!(ratio_to_string(RATIO_INFINITE), "∞:1");
        assert_eq!(string_to_ratio("∞:1"), Some(RATIO_INFINITE));
        assert!(ratio_value(RATIO_INFINITE).is_infinite());
        assert_eq!(hz_to_string(120.0), "120 Hz");
        assert_eq!(hz_to_string(2_500.0), "2.50 kHz");
        assert_eq!(string_to_hz("2.5 kHz"), Some(2_500.0));
        assert_eq!(string_to_hz("2k"), Some(2_000.0));
        assert_eq!(string_to_hz("120 Hz"), Some(120.0));
    }

    #[test]
    fn every_band_parameter_has_its_own_id() {
        let params = MultibandParams::default();
        let ids: Vec<String> = params.param_map().into_iter().map(|(id, _, _)| id).collect();
        for name in ["threshold", "ratio", "knee", "attack", "release", "makeup", "solo", "mute", "bypass"] {
            for n in 1..=BANDS {
                assert!(ids.contains(&format!("{name}_{n}")), "{name}_{n} missing from {ids:?}");
            }
        }
        for id in ["xover_low", "xover_high", "detection", "input", "output", "mix", "link"] {
            assert!(ids.contains(&id.to_owned()), "{id}");
        }
    }

    /// Sets every parameter a preset sets, the way a host does.
    fn load(params: &MultibandParams, preset: &presets::Preset) {
        for (id, ptr, _) in params.param_map() {
            // SAFETY: the parameters outlive the call, and nothing else reads them meanwhile.
            unsafe {
                if let Some(t) = preset.target(&id, ptr) {
                    ptr._internal_set_normalized_value(t);
                }
            }
        }
    }

    fn set_plain<P: Param>(param: &P, plain: P::Plain) {
        // SAFETY: as in `load`.
        unsafe { param.as_ptr()._internal_set_normalized_value(param.preview_normalized(plain)) };
    }

    #[test]
    fn simple_view_flags_hidden_controls_that_shape_the_sound() {
        let params = MultibandParams::default();
        assert!(params.hidden_changes().is_empty());
        set_plain(&params.bands[2].release, 500.0);
        set_plain(&params.input, 3.0);
        assert_eq!(params.hidden_changes(), ["Release", "Input"]);
        // Controls the simple view shows don't count.
        set_plain(&params.bands[0].threshold, -30.0);
        set_plain(&params.crossover_low, 300.0);
        set_plain(&params.output, -3.0);
        assert_eq!(params.hidden_changes().len(), 2);
    }

    #[test]
    fn the_view_is_saved_with_the_session() {
        let params = MultibandParams::default();
        params.advanced_view.store(true, Ordering::Relaxed);
        let saved = params.serialize_fields();
        let loaded = MultibandParams::default();
        assert!(!loaded.advanced_view.load(Ordering::Relaxed));
        loaded.deserialize_fields(&saved);
        assert!(loaded.advanced_view.load(Ordering::Relaxed));
    }

    fn reset_smoothers(params: &MultibandParams) {
        for p in [&params.crossover_low, &params.crossover_high, &params.input, &params.output, &params.mix, &params.link] {
            p.smoothed.reset(p.value());
        }
        for band in &params.bands {
            for p in [&band.threshold, &band.makeup] {
                p.smoothed.reset(p.value());
            }
        }
    }

    #[test]
    fn nan_free_through_every_preset() {
        for preset in &presets::PRESETS {
            let params = MultibandParams::default();
            load(&params, preset);
            reset_smoothers(&params);
            let mut compressor = MultibandCompressor::new(48_000.0);
            let mut deepest = 0.0f32;
            let mut out = [0.0; 2];
            // Loud tones in every band, in bursts and near-silences, so every preset compresses
            // and releases.
            for i in 0..96_000 {
                let t = i as f32 / 48_000.0;
                let burst = if (i / 6_000) % 2 == 0 { 1.0 } else { 0.05 };
                let x = burst
                    * [60.0, 400.0, 1_500.0, 8_000.0]
                        .iter()
                        .map(|f| 0.3 * (std::f32::consts::TAU * f * t).sin())
                        .sum::<f32>();
                compressor.set(&params.next_settings());
                let frame = compressor.process(&[x, -0.5 * x], &mut out);
                assert!(out.iter().all(|v| v.is_finite()), "{}: {out:?} at {i}", preset.name);
                for r in frame.gain_reduction_db {
                    deepest = deepest.min(r);
                }
            }
            assert!(deepest < -1.0, "{} never compresses: {deepest} dB", preset.name);
        }
    }

    #[test]
    fn presets_name_real_parameters_in_range() {
        let params = MultibandParams::default();
        let map = params.param_map();
        let names: Vec<_> = presets::PRESETS.iter().map(|p| p.name).collect();
        let unique: std::collections::BTreeSet<_> = names.iter().collect();
        assert_eq!(names.len(), unique.len(), "{names:?}");
        for id in presets::KEPT {
            assert!(map.iter().any(|(i, _, _)| i == id), "kept {id} isn't a parameter");
        }
        for preset in &presets::PRESETS {
            for &(id, plain) in preset.values {
                assert!(!presets::KEPT.contains(&id), "{}: sets kept {id}", preset.name);
                let (_, ptr, _) = map
                    .iter()
                    .find(|(i, _, _)| i == id)
                    .unwrap_or_else(|| panic!("{}: no parameter {id}", preset.name));
                let back = unsafe { ptr.preview_plain(ptr.preview_normalized(plain)) };
                assert!((back - plain).abs() <= plain.abs() * 1e-3 + 1e-3, "{}: {id} = {plain} comes back as {back}", preset.name);
            }
            // The crossovers are already spaced, so the knobs show where the bands really split.
            let set = |id: &str| preset.values.iter().find(|(i, _)| *i == id).map(|&(_, v)| v);
            if let (Some(low), Some(high)) = (set("xover_low"), set("xover_high")) {
                assert_eq!(crossover::spaced([low, high]), [low, high], "{}", preset.name);
            }
        }
    }

    #[test]
    fn an_applied_preset_is_recognised_until_a_knob_moves() {
        let params = MultibandParams::default();
        assert!(presets::current(&params).is_none());
        for preset in &presets::PRESETS {
            load(&params, preset);
            assert_eq!(presets::current(&params).map(|p| p.name), Some(preset.name));
            // The kept controls don't count.
            set_plain(&params.output, -6.0);
            set_plain(&params.bands[1].solo, true);
            set_plain(&params.bands[2].mute, true);
            assert_eq!(presets::current(&params).map(|p| p.name), Some(preset.name));
        }
        set_plain(&params.bands[1].threshold, -33.3);
        assert!(presets::current(&params).is_none());
    }
}
