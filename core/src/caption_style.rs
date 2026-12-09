use serde::Serialize;
use serde_json::Value;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const MAX_STYLE_MESSAGE: usize = 64 * 1024;
const MAX_BACKGROUND_URL: usize = 60 * 1024 + "data:image/webp;base64,".len();

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptionStyle {
    font: Option<String>,
    font_file: Option<String>,
    background_image: Option<String>,
    background_fill: bool,
    background_scale: f64,
    background_insets: Option<[f64; 2]>,
    background_slices: Option<[f64; 4]>,
    terminal: bool,
    bubble: bool,
    hue: u8,
    size: f64,
    hold: f64,
    outline: f64,
    shadow: f64,
    blur: f64,
    distance: f64,
    letter_spacing: f64,
    line_height: f64,
    translation_mode: String,
    show_preview: bool,
    text_color: String,
    outline_color: String,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        Self {
            font: None,
            font_file: None,
            background_image: None,
            background_fill: false,
            background_scale: 1.0,
            background_insets: None,
            background_slices: None,
            terminal: false,
            bubble: false,
            hue: 116,
            size: 50.0,
            hold: 4.0,
            outline: 8.0,
            shadow: 55.0,
            blur: 5.0,
            distance: 3.0,
            letter_spacing: 1.1,
            line_height: 1.18,
            translation_mode: "both".into(),
            show_preview: true,
            text_color: "#ffffff".into(),
            outline_color: "#000000".into(),
        }
    }
}

impl CaptionStyle {
    fn apply(&mut self, patch: &Value) -> bool {
        let before = self.clone();
        let manual_font = patch.get("fontFile").is_none();
        match &patch["font"] {
            Value::Null if patch.get("font").is_some() => {
                self.font = None;
                if manual_font {
                    self.font_file = None;
                }
            }

            Value::String(name) => {
                let name = name.trim();
                if name.len() <= 120 && !name.chars().any(char::is_control) {
                    self.font = (!name.is_empty()).then(|| name.into());
                    if manual_font {
                        self.font_file = None;
                    }
                }
            }
            _ => {}
        }
        if let Some(value) = patch.get("fontFile") {
            if value.is_null() {
                self.font_file = None;
            } else if let Some(url) = value.as_str().filter(|url| {
                url.len() <= 1024
                    && url.starts_with("https://")
                    && !url.chars().any(|ch| ch.is_whitespace() || ch.is_control())
            }) {
                self.font_file = Some(url.into());
            }
        }
        if let Some(hue) = patch["hue"].as_u64().and_then(|hue| u8::try_from(hue).ok()) {
            self.hue = hue;
        }
        if let Some(fill) = patch["backgroundFill"].as_bool() {
            self.background_fill = fill;
        }
        if let Some(terminal) = patch["terminal"].as_bool() {
            self.terminal = terminal;
        }
        if let Some(bubble) = patch["bubble"].as_bool() {
            self.bubble = bubble;
        }
        if let Some(value) = patch.get("backgroundInsets") {
            if value.is_null() {
                self.background_insets = None;
            } else if let Some(insets) = value.as_array().filter(|items| items.len() == 2) {
                if let (Some(left), Some(right)) = (insets[0].as_f64(), insets[1].as_f64()) {
                    if (0.0..=0.45).contains(&left) && (0.0..=0.45).contains(&right) {
                        self.background_insets = Some([left, right]);
                    }
                }
            }
        }
        if let Some(value) = patch.get("backgroundSlices") {
            if value.is_null() {
                self.background_slices = None;
            } else if let Ok(slices) = serde_json::from_value::<[f64; 4]>(value.clone()) {
                if slices.iter().all(|part| (0.0..1.0).contains(part))
                    && slices[0] + slices[2] < 1.0
                    && slices[1] + slices[3] < 1.0
                {
                    self.background_slices = Some(slices);
                }
            }
        }
        if let Some(value) = patch.get("backgroundImage") {
            if value.is_null() {
                self.background_image = None;
            } else if let Some(url) = value.as_str().filter(|url| {
                url.len() <= MAX_BACKGROUND_URL
                    && url
                        .strip_prefix("data:image/png;base64,")
                        .or_else(|| url.strip_prefix("data:image/webp;base64,"))
                        .is_some_and(|data| {
                            !data.is_empty()
                                && data.bytes().all(|byte| {
                                    byte.is_ascii_alphanumeric()
                                        || matches!(byte, b'+' | b'/' | b'=')
                                })
                        })
            }) {
                self.background_image = Some(url.into());
            }
        }
        if let Some(value) = patch.get("translationMode") {
            if let Some(mode) = value
                .as_str()
                .filter(|mode| matches!(*mode, "both" | "source" | "target"))
            {
                self.translation_mode = mode.into();
            }
        }
        if let Some(value) = patch["showPreview"].as_bool() {
            self.show_preview = value;
        }
        for (key, field, min, max) in [
            ("size", &mut self.size, 12.0, 150.0),
            ("backgroundScale", &mut self.background_scale, 1., 4.),
            ("hold", &mut self.hold, 0.5, 30.0),
            ("outline", &mut self.outline, 0.0, 24.0),
            ("shadow", &mut self.shadow, 0.0, 100.0),
            ("blur", &mut self.blur, 0.0, 16.0),
            ("distance", &mut self.distance, 0.0, 32.0),
            ("letterSpacing", &mut self.letter_spacing, 0.8, 1.5),
            ("lineHeight", &mut self.line_height, 0.8, 2.0),
        ] {
            if let Some(value) = patch[key].as_f64().filter(|value| value.is_finite()) {
                *field = value.clamp(min, max);
            }
        }
        for (key, field) in [
            ("textColor", &mut self.text_color),
            ("outlineColor", &mut self.outline_color),
        ] {
            if let Some(color) = patch[key]
                .as_str()
                .and_then(|color| color.strip_prefix('#'))
            {
                if color.len() == 6 && color.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    *field = format!("#{}", color.to_ascii_lowercase());
                }
            }
        }
        *self != before
    }

    pub fn hold(&self) -> Duration {
        Duration::from_secs_f64(self.hold)
    }
}

pub struct StyleState {
    value: CaptionStyle,
    path: Option<PathBuf>,
    pending_save: Option<(Instant, Instant)>,
}

impl Default for StyleState {
    fn default() -> Self {
        Self::at_path(None)
    }
}

impl StyleState {
    pub fn load() -> Self {
        let path = std::env::var_os("NOWSUB_STATE_DIR")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        Self::at_path(path)
    }

    fn at_path(path: Option<PathBuf>) -> Self {
        let mut value = CaptionStyle::default();
        if let Some(patch) = path.as_deref().and_then(|root| nowsub_state::get(root, "caption-style")) {
            value.apply(&patch);
        }
        Self {
            value,
            path,
            pending_save: None,
        }
    }

    pub fn apply(&mut self, patch: &Value) -> bool {
        if !self.value.apply(patch) {
            return false;
        }
        if self.path.is_some() {
            let now = Instant::now();
            let first = self.pending_save.map_or(now, |(first, _)| first);
            self.pending_save = Some((first, now));
        }
        true
    }

    pub fn hold(&self) -> Duration {
        self.value.hold()
    }

    pub fn snapshot(&self) -> String {
        serde_json::json!({"type": "style", "data": self.value}).to_string()
    }

    pub fn save_pending(&mut self, flush: bool) {
        if let (Some((first, updated)), Some(path)) = (self.pending_save, &self.path) {
            if flush
                || updated.elapsed() >= Duration::from_millis(120)
                || first.elapsed() >= Duration::from_secs(1)
            {
                self.pending_save = None;
                let result = serde_json::to_value(&self.value)
                    .map_err(std::io::Error::from)
                    .and_then(|value| nowsub_state::set(path, "caption-style", value));
                if let Err(error) = result {
                    eprintln!("[ws] 无法保存字幕样式：{error}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;

    #[test]
    fn style_changes_preserve_unspecified_fields_and_survive_restart() {
        let directory = std::env::temp_dir().join(format!("nowsub-style-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.clone();
        let mut style = StyleState::at_path(Some(path.clone()));
        assert_eq!(style.value.letter_spacing, 1.1);
        assert!(style.apply(
            &json!({"size": 999, "font": "Arial", "textColor": "#AA7702", "terminal": true})
        ));
        assert!(style.apply(&json!({"translationMode": "target"})));
        assert!(!style.apply(&json!({"translationMode": "invalid"})));
        style.save_pending(true);
        assert!(style.apply(&json!({"showPreview": false})));
        assert!(!style.apply(&json!({"showPreview": "no"})));
        style.save_pending(true);
        assert!(style.apply(&json!({"hold": 0.75, "font": null, "outlineColor": "inherit"})));
        style.save_pending(true);

        assert_eq!(
            StyleState::at_path(Some(path.clone())).value.letter_spacing,
            1.1
        );
        assert!(style.apply(&json!({"letterSpacing": 1.18, "lineHeight": 1.4})));
        style.save_pending(true);
        let loaded = StyleState::at_path(Some(path));
        assert_eq!(loaded.value.size, 150.0);
        assert_eq!(loaded.value.hold, 0.75);
        assert_eq!(loaded.value.font, None);
        assert_eq!(loaded.value.text_color, "#aa7702");
        assert_eq!(loaded.value.outline_color, "#000000");
        assert!(loaded.value.terminal);
        assert_eq!(loaded.value.translation_mode, "target");
        assert!(!loaded.value.show_preview);
        assert_eq!(loaded.value.letter_spacing, 1.18);
        assert_eq!(loaded.value.line_height, 1.4);
        fs::remove_file(directory.join("nowsub.json")).unwrap();
        fs::remove_file(directory.join(".nowsub-lock")).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
