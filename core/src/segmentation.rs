use serde::{Deserialize, Serialize};
use std::path::Path;

pub const STATE_KEY: &str = "segmentation";
const MIN_VAD_THRESHOLD: f64 = 0.02;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Segmentation {
    pub text_chars: usize,
    pub comma: bool,
    pub sentence_end: bool,
    pub silence_ms: u64,
    pub max_speech_seconds: u64,
    pub interim_ms: u64,
    pub min_speech_ms: u64,
    pub vad_threshold: f64,
    pub min_rms: f64,
    pub overlap_ms: u64,
}

impl Default for Segmentation {
    fn default() -> Self {
        Self {
            text_chars: 14,
            comma: true,
            sentence_end: true,
            silence_ms: 250,
            max_speech_seconds: 30,
            interim_ms: 500,
            min_speech_ms: 200,
            vad_threshold: 0.5,
            min_rms: 0.012,
            overlap_ms: 100,
        }
    }
}

impl Segmentation {
    pub fn valid(&self) -> bool {
        self.text_chars <= 120
            && (50..=2500).contains(&self.silence_ms)
            && (1..=60).contains(&self.max_speech_seconds)
            && (self.interim_ms == 0 || (50..=5000).contains(&self.interim_ms))
            && self.min_speech_ms <= 2000
            && (MIN_VAD_THRESHOLD..=0.99).contains(&self.vad_threshold)
            && (0.0..=0.2).contains(&self.min_rms)
            && self.overlap_ms <= 500
    }

    pub fn load(state: &Path) -> Option<Self> {
        Self::from_saved(nowsub_state::get(state, STATE_KEY)?)
    }

    fn from_saved(value: serde_json::Value) -> Option<Self> {
        let mut options: Self = serde_json::from_value(value).ok()?;
        // Older releases accepted 0.01, which the Silero VAD rejects.
        if (0.01..MIN_VAD_THRESHOLD).contains(&options.vad_threshold) {
            options.vad_threshold = MIN_VAD_THRESHOLD;
        }
        options.valid().then_some(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn older_preferences_keep_defaults_and_zero_switches_remain_valid() {
        let options: Segmentation = serde_json::from_value(json!({
            "textChars": 0, "interimMs": 0, "minRms": 0.0
        })).unwrap();
        assert!(options.valid());
        assert_eq!(options.silence_ms, 250);
        assert_eq!(serde_json::from_value::<Segmentation>(json!(options)).unwrap(), options);
        assert!(!Segmentation { vad_threshold: 1.0, ..options }.valid());
    }

    #[test]
    fn legacy_vad_threshold_is_raised_without_resetting_other_settings() {
        let saved = Segmentation {
            vad_threshold: 0.01,
            silence_ms: 500,
            ..Segmentation::default()
        };
        assert!(!saved.valid());
        let restored = Segmentation::from_saved(json!(saved)).unwrap();
        assert_eq!(
            restored,
            Segmentation {
                vad_threshold: 0.02,
                ..saved
            }
        );
        assert!(restored.valid());
    }
}
