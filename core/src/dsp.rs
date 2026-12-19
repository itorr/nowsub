mod spectral;

use nowsub_module_api::AudioChunk;
use serde_json::{json, Map, Value};
use sherpa_onnx::LinearResampler;
use spectral::{Denoiser, Learner, Profile};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const STATE_KEY: &str = "input-dsp";
pub const GATE_MIN_DB: f32 = -60.0;
pub const GATE_MAX_DB: f32 = 0.0;
pub const GAIN_MIN_DB: f32 = -9.0;
pub const GAIN_MAX_DB: f32 = 32.0;

// Human speech dynamics: fast enough for plosives, smooth enough for syllable flow.
const GAIN_SMOOTH_S: f32 = 0.005;
const GATE_HYSTERESIS_DB: f32 = 3.0;
const GATE_DETECTOR_ATTACK_S: f32 = 0.001;
const GATE_DETECTOR_RELEASE_S: f32 = 0.025;
const GATE_HOLD_S: f32 = 0.150;
const GATE_ATTACK_S: f32 = 0.003;
const GATE_RELEASE_S: f32 = 0.120;

const COMP_THRESHOLD_DB: f32 = -18.0;
const COMP_KNEE_DB: f32 = 12.0;
const COMP_RATIO: f32 = 3.0;
const COMP_ATTACK_S: f32 = 0.008;
const COMP_RELEASE_S: f32 = 0.120;

const LIMITER_ONSET_DB: f32 = -6.0;
const LIMITER_CEILING_DB: f32 = -0.3;
const LIMITER_RELEASE_S: f32 = 0.050;

const MIN_LINEAR: f32 = 1e-6;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DspSettings {
    pub gate_db: f32,
    pub gain_db: f32,
    denoise: bool,
    profile: Option<Arc<Profile>>,
    learning: Option<Instant>,
}

impl Default for DspSettings {
    fn default() -> Self {
        Self {
            gate_db: GATE_MIN_DB,
            gain_db: 0.0,
            denoise: false,
            profile: None,
            learning: None,
        }
    }
}

impl DspSettings {
    fn valid(&self) -> bool {
        self.gate_db.is_finite()
            && (GATE_MIN_DB..=GATE_MAX_DB).contains(&self.gate_db)
            && self.gain_db.is_finite()
            && (GAIN_MIN_DB..=GAIN_MAX_DB).contains(&self.gain_db)
    }

    fn apply(&mut self, patch: &Value) {
        if let Some(gate) = patch["gateDb"].as_f64() {
            let gate = gate as f32;
            if gate.is_finite() && (GATE_MIN_DB..=GATE_MAX_DB).contains(&gate) {
                self.gate_db = gate;
            }
        }
        if let Some(gain) = patch["gainDb"].as_f64() {
            let gain = gain as f32;
            if gain.is_finite() && (GAIN_MIN_DB..=GAIN_MAX_DB).contains(&gain) {
                self.gain_db = gain;
            }
        }
        if let Some(enabled) = patch["denoise"].as_bool() {
            self.denoise = enabled && self.profile.is_some();
            self.learning = None;
        }
    }
}

pub(crate) struct NoiseSample {
    started: Instant,
    profile: Option<Profile>,
}

#[derive(Default)]
pub(crate) struct DspState {
    value: DspSettings,
    path: Option<PathBuf>,
    dirty: Map<String, Value>,
    pending_save: Option<(Instant, Instant)>,
    save_now: bool,
    changed: bool,
    learn_failed: bool,
    save_failed: bool,
}

// Other instances may have learned a profile since this service started.
pub fn save_changes(path: &Path, changes: &Map<String, Value>) -> std::io::Result<()> {
    nowsub_state::edit(path, |data| {
        let saved = data.entry(STATE_KEY).or_insert_with(|| json!({}));
        if !saved.is_object() {
            *saved = json!({});
        }
        if changes.iter().all(|(key, value)| saved[key] == *value) {
            return false;
        }
        for (key, value) in changes {
            saved[key] = value.clone();
        }
        true
    })
}

impl DspState {
    pub fn load() -> Self {
        let path = std::env::var_os("NOWSUB_STATE_DIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        Self::at_path(path)
    }

    pub(crate) fn at_path(path: Option<PathBuf>) -> Self {
        let mut value = DspSettings::default();
        if let Some(mut patch) = path
            .as_deref()
            .and_then(|root| nowsub_state::get(root, STATE_KEY))
        {
            value.profile = patch
                .get_mut("noiseProfile")
                .and_then(|p| serde_json::from_value::<Profile>(p.take()).ok())
                .filter(Profile::valid)
                .map(Arc::new);
            // Older builds allowed input attenuation down to -24 dB.
            if patch["gainDb"]
                .as_f64()
                .is_some_and(|db| (-24.0..-9.0).contains(&db))
            {
                patch["gainDb"] = json!(GAIN_MIN_DB);
            }
            value.apply(&patch);
        }
        Self {
            value,
            path,
            ..Self::default()
        }
    }

    pub fn settings(&self) -> DspSettings {
        self.value.clone()
    }

    pub fn apply(&mut self, patch: &Value) -> bool {
        let before = self.settings();
        self.value.apply(patch);
        if patch["learnNoise"] == true && self.value.learning.is_none() {
            self.value.learning = Some(Instant::now());
            self.learn_failed = false;
        }
        self.save_now |= patch["flush"] == true;
        if self.value == before {
            let retry = self.save_failed
                && (patch["gainDb"].is_number()
                    || patch["gateDb"].is_number()
                    || patch["denoise"].is_boolean());
            self.save_now |= retry;
            return retry;
        }
        if self.value.gate_db != before.gate_db {
            self.dirty
                .insert("gateDb".into(), json!(self.value.gate_db));
        }
        if self.value.gain_db != before.gain_db {
            self.dirty
                .insert("gainDb".into(), json!(self.value.gain_db));
        }
        if self.value.denoise != before.denoise {
            self.dirty
                .insert("denoise".into(), json!(self.value.denoise));
            self.save_now = true;
        }
        if self.value.gate_db != before.gate_db || self.value.gain_db != before.gain_db {
            let now = Instant::now();
            let first = self.pending_save.map_or(now, |(first, _)| first);
            self.pending_save = Some((first, now));
        }
        self.changed = true;
        true
    }

    pub(crate) fn finish(&mut self, sample: NoiseSample) {
        if self.value.learning != Some(sample.started) {
            return;
        }
        self.value.learning = None;
        self.learn_failed = sample.profile.is_none();
        if let Some(profile) = sample.profile {
            self.dirty.insert("noiseProfile".into(), json!(profile));
            self.dirty.insert("denoise".into(), json!(true));
            self.save_now = true;
            self.value.profile = Some(Arc::new(profile));
            self.value.denoise = true;
        }
        self.changed = true;
    }

    pub fn attach(&self, snapshot: &mut Value) {
        snapshot["gateDb"] = json!(self.value.gate_db);
        snapshot["gainDb"] = json!(self.value.gain_db);
        snapshot["denoise"] = json!(self.value.denoise);
        snapshot["hasNoiseProfile"] = json!(self.value.profile.is_some());
        snapshot["learning"] = json!(self.value.learning.is_some());
        snapshot["learnFailed"] = json!(self.learn_failed);
        snapshot["saveFailed"] = json!(self.save_failed);
        snapshot["savePending"] = json!(self.pending_save.is_some());
    }

    pub fn snapshot(&self, ack: Option<u64>) -> String {
        let mut snapshot = json!({"type": "inputDsp"});
        self.attach(&mut snapshot);
        if let Some(id) = ack {
            snapshot["ack"] = json!(id);
        }
        snapshot.to_string()
    }

    pub fn flush_changes(&mut self, shutdown: bool) -> bool {
        if let Some(started) = self
            .value
            .learning
            .filter(|t| t.elapsed() >= Duration::from_secs(5))
        {
            self.finish(NoiseSample {
                started,
                profile: None,
            });
        }
        let changed = std::mem::take(&mut self.changed);
        let due = std::mem::take(&mut self.save_now)
            || shutdown
            || self.path.is_none()
            || self.pending_save.is_some_and(|(first, updated)| {
                updated.elapsed() >= Duration::from_millis(120)
                    || first.elapsed() >= Duration::from_secs(1)
            });
        if !due || self.dirty.is_empty() {
            return changed;
        }
        self.pending_save = None;
        self.save_failed = self
            .path
            .as_ref()
            .is_some_and(|path| save_changes(path, &self.dirty).is_err());
        if !self.save_failed {
            self.dirty.clear();
        }
        true
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct InputLevel {
    pub peak: f32,
    pub blocked_peak: f32,
}

pub(crate) struct Compander {
    settings: DspSettings,
    gain_linear: f32,
    gate_env: f32,
    gate_gain: f32,
    gate_open: bool,
    gate_hold: u32,
    learner: Option<Learner>,
    learning_resampler: Option<LinearResampler>,
    denoiser: Denoiser,
    comp_env: f32,
    lim_env: f32,
}

impl Compander {
    pub fn new(settings: DspSettings) -> Self {
        let settings = if settings.valid() {
            settings
        } else {
            DspSettings::default()
        };
        Self {
            learner: settings.learning.map(|_| Learner::default()),
            learning_resampler: None,
            denoiser: Denoiser::default(),
            gain_linear: db_to_lin(settings.gain_db),
            gate_env: 0.0,
            gate_gain: if settings.gate_db <= GATE_MIN_DB {
                1.0
            } else {
                0.0
            },
            gate_open: settings.gate_db <= GATE_MIN_DB,
            gate_hold: 0,
            comp_env: 0.0,
            lim_env: 0.0,
            settings,
        }
    }

    pub fn set_settings(&mut self, settings: DspSettings) {
        if settings.valid() {
            if self.settings.learning != settings.learning {
                self.learner = settings.learning.map(|_| Learner::default());
                self.learning_resampler = None;
            }
            if self.settings.denoise != settings.denoise
                || self.settings.profile != settings.profile
            {
                self.denoiser.reset();
            }
            self.settings = settings;
        }
    }

    pub fn learning_since(&self) -> Option<Instant> {
        self.learner.as_ref()?;
        self.settings.learning
    }

    pub fn process_chunk(
        &mut self,
        chunk: AudioChunk,
        resampler: Option<&LinearResampler>,
    ) -> (Vec<f32>, InputLevel, Option<NoiseSample>) {
        // Learning only sees fresh input. Recognition still receives every queued block.
        let learned = self.learn_chunk(&chunk);
        let mut samples = if let Some(r) = resampler {
            r.resample(&chunk.samples, false)
        } else {
            chunk.samples
        };
        let level = self.process(&mut samples, 16000.0);
        (samples, level, learned)
    }

    fn learn_chunk(&mut self, chunk: &AudioChunk) -> Option<NoiseSample> {
        if chunk.captured_at? < self.learning_since()? {
            return None;
        }
        if chunk.sample_rate == 16000 {
            return self.learn(&chunk.samples);
        }
        // Recognition's resampler can still contain speech from before the request.
        if self.learning_resampler.is_none() {
            self.learning_resampler = LinearResampler::create(chunk.sample_rate, 16000);
        }
        let samples = self
            .learning_resampler
            .as_ref()?
            .resample(&chunk.samples, false);
        self.learn(&samples)
    }

    fn learn(&mut self, raw: &[f32]) -> Option<NoiseSample> {
        let learner = self.learner.as_mut()?;
        if raw.iter().any(|&s| learner.push(s)) {
            return Some(NoiseSample {
                started: self.settings.learning?,
                profile: self.learner.take()?.finish(),
            });
        }
        None
    }

    pub(crate) fn cancel_learning(&mut self) -> Option<NoiseSample> {
        self.learner.take()?;
        Some(NoiseSample {
            started: self.settings.learning?,
            profile: None,
        })
    }

    pub fn reset(&mut self) {
        self.denoiser.reset();
        self.gain_linear = db_to_lin(self.settings.gain_db);
        self.gate_env = 0.0;
        self.gate_open = self.settings.gate_db <= GATE_MIN_DB;
        self.gate_gain = if self.gate_open { 1.0 } else { 0.0 };
        self.gate_hold = 0;
        self.comp_env = 0.0;
        self.lim_env = 0.0;
    }

    /// Processes 16 kHz mono PCM (gain -> gate -> spectral denoise -> compressor -> limiter)
    /// and meters the post-denoise peak separately from input blocked by the gate.
    pub fn process(&mut self, samples: &mut [f32], sample_rate: f32) -> InputLevel {
        let mut level = InputLevel::default();
        if samples.is_empty() || !sample_rate.is_finite() || sample_rate <= 0.0 {
            return level;
        }
        let target_gain = db_to_lin(self.settings.gain_db);
        let gain_coeff = coeff(GAIN_SMOOTH_S, sample_rate);

        let gate_active = self.settings.gate_db > GATE_MIN_DB;
        let gate_open_th = db_to_lin(self.settings.gate_db);
        let gate_close_th = db_to_lin(self.settings.gate_db - GATE_HYSTERESIS_DB);
        let gate_det_atk = coeff(GATE_DETECTOR_ATTACK_S, sample_rate);
        let gate_det_rel = coeff(GATE_DETECTOR_RELEASE_S, sample_rate);
        let gate_hold_samples = (GATE_HOLD_S * sample_rate).round() as u32;
        let gate_atk = coeff(GATE_ATTACK_S, sample_rate);
        let gate_rel = coeff(GATE_RELEASE_S, sample_rate);

        let comp_atk = coeff(COMP_ATTACK_S, sample_rate);
        let comp_rel = coeff(COMP_RELEASE_S, sample_rate);
        let lim_rel = coeff(LIMITER_RELEASE_S, sample_rate);
        let ceiling = db_to_lin(LIMITER_CEILING_DB);
        let profile = self
            .settings
            .profile
            .as_deref()
            .filter(|_| self.settings.denoise);

        for sample in samples {
            let input = if sample.is_finite() { *sample } else { 0.0 };

            // 1. Smoothed input gain.
            self.gain_linear = smooth(self.gain_linear, target_gain, gain_coeff);
            let gained = input * self.gain_linear;
            let abs_gained = gained.abs();

            // 2. Noise gate with hysteresis and speech hold time.
            let gate_target = if !gate_active {
                self.gate_open = true;
                self.gate_hold = 0;
                1.0
            } else {
                self.gate_env = follow(self.gate_env, abs_gained, gate_det_atk, gate_det_rel);
                if self.gate_env >= gate_open_th {
                    self.gate_open = true;
                    self.gate_hold = gate_hold_samples;
                } else if self.gate_open && self.gate_env >= gate_close_th {
                    self.gate_hold = gate_hold_samples;
                } else if self.gate_hold > 0 {
                    self.gate_hold -= 1;
                } else {
                    self.gate_open = false;
                }
                if self.gate_open {
                    1.0
                } else {
                    level.blocked_peak = level.blocked_peak.max(abs_gained);
                    0.0
                }
            };
            self.gate_gain = follow(self.gate_gain, gate_target, gate_atk, gate_rel);
            if !self.gate_open && self.gate_gain < 1e-5 {
                self.gate_gain = 0.0;
            }
            let mut gated = gained * self.gate_gain;
            if let Some(profile) = profile {
                gated = self.denoiser.process(gated, self.gain_linear, profile);
            }
            level.peak = level.peak.max(gated.abs());

            // 3. Soft-knee voice compressor tuned for human speech.
            self.comp_env = follow(self.comp_env, gated.abs(), comp_atk, comp_rel);
            let comp_db = lin_to_db(self.comp_env);
            let comp_gr = db_to_lin(compressor_out_db(comp_db) - comp_db);
            let compressed = gated * comp_gr;

            // 4. Instant attack catches the first peak even after silence.
            self.lim_env = compressed.abs().max(self.lim_env * lim_rel);
            let lim_db = lin_to_db(self.lim_env);
            let lim_gr = if lim_db > LIMITER_ONSET_DB {
                db_to_lin(limiter_out_db(lim_db) - lim_db)
            } else {
                1.0
            };
            *sample = (compressed * lim_gr).clamp(-ceiling, ceiling);
        }

        level.peak = level.peak.min(1.0);
        level.blocked_peak = level.blocked_peak.min(1.0);
        level
    }
}

fn coeff(tau_seconds: f32, sample_rate: f32) -> f32 {
    (-1.0 / (tau_seconds * sample_rate)).exp()
}

fn smooth(current: f32, target: f32, c: f32) -> f32 {
    target + c * (current - target)
}

fn follow(current: f32, target: f32, atk: f32, rel: f32) -> f32 {
    smooth(current, target, if target > current { atk } else { rel })
}

fn db_to_lin(db: f32) -> f32 {
    10.0_f32.powf(db * 0.05)
}

fn lin_to_db(linear: f32) -> f32 {
    20.0 * linear.max(MIN_LINEAR).log10()
}

fn compressor_out_db(input_db: f32) -> f32 {
    let half_knee = COMP_KNEE_DB * 0.5;
    let delta = input_db - COMP_THRESHOLD_DB;
    if delta <= -half_knee {
        input_db
    } else if delta < half_knee {
        let x = delta + half_knee;
        input_db + (1.0 / COMP_RATIO - 1.0) * (x * x) / (2.0 * COMP_KNEE_DB)
    } else {
        COMP_THRESHOLD_DB + delta / COMP_RATIO
    }
}

fn limiter_out_db(input_db: f32) -> f32 {
    if input_db <= LIMITER_ONSET_DB {
        return input_db;
    }
    let headroom = LIMITER_CEILING_DB - LIMITER_ONSET_DB;
    LIMITER_ONSET_DB + headroom * ((input_db - LIMITER_ONSET_DB) / headroom).tanh()
}
