use crate::{cli::Args, modules};
use anyhow::{ensure, Result};
use libloading::Library;
use nowsub_module_api::{AsrApi, Bytes, Handle, TranslationApi};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;

#[derive(Clone, Deserialize)]
pub struct Caption {
    pub text: String,
    pub lang: Option<String>,
    pub emotion: Option<String>,
    pub event: Option<String>,
    #[serde(default)]
    pub ends_sentence: bool,
}

pub struct RecognizerModule {
    _library: Library,
    api: *const AsrApi,
}
pub struct Recognizer {
    _module: Arc<RecognizerModule>,
    raw: Handle,
}

/// 云端识别放在独立的识别线程里串行调用，模块句柄可以跨线程移动。
unsafe impl Send for Recognizer {}

impl RecognizerModule {
    pub fn load(args: &Args) -> Result<Self> {
        let (_library, api) =
            unsafe { modules::load(args, &args.recognizer, "asr", b"nowsub_asr_v1\0") }?;
        Ok(Self { _library, api })
    }

    pub fn create(self: &Arc<Self>, args: &Args) -> Result<Recognizer> {
        let config = serde_json::to_vec(
            &json!({"model":args.model,"tokens":args.tokens,"language":args.sv_language(),
            "threads":args.num_threads,"use_itn":args.use_itn,"debug":args.debug}),
        )?;
        let raw = unsafe { ((*self.api).open)(Bytes::borrowed(&config)) };
        ensure!(!raw.is_null(), "识别模块初始化失败");
        Ok(Recognizer {
            _module: Arc::clone(self),
            raw,
        })
    }
}

impl Recognizer {
    pub fn transcribe(&self, rate: i32, samples: &[f32]) -> Option<Caption> {
        let mut result = Vec::new();
        unsafe {
            ((*self._module.api).decode)(
                self.raw,
                samples.as_ptr(),
                samples.len(),
                rate as u32,
                modules::collect,
                (&mut result as *mut Vec<u8>).cast(),
            );
        }
        serde_json::from_slice(&result).ok()
    }
}

impl Drop for Recognizer {
    fn drop(&mut self) {
        unsafe { ((*self._module.api).close)(self.raw) }
    }
}

pub struct Translator {
    _library: Library,
    api: *const TranslationApi,
    raw: Handle,
}

impl Translator {
    pub fn load(args: &Args) -> Result<Option<Self>> {
        let Some(name) = &args.translator else {
            return Ok(None);
        };
        let target = args.target_language.as_deref().unwrap_or("auto");
        Self::open(args, name, target, None).map(Some)
    }

    pub fn open(args: &Args, name: &str, target: &str, selection: Option<&str>) -> Result<Self> {
        let (_library, api) =
            unsafe { modules::load::<TranslationApi>(args, name, "tr", b"nowsub_translate_v1\0") }?;
        let mut config = json!({"target":target});
        if let Some(selection) =
            selection.filter(|selection| name == "local" && selection.contains('-'))
        {
            config["directions"] = json!(selection.split(',').collect::<Vec<_>>());
        }
        let config = serde_json::to_vec(&config)?;
        let raw = unsafe { ((*api).open)(Bytes::borrowed(&config)) };
        ensure!(!raw.is_null(), "翻译模块初始化失败");
        Ok(Self { _library, api, raw })
    }

    /// 翻译附加在字幕消息中，保留识别得到的原文。
    pub fn translate(&self, text: &str, language: Option<&str>) -> Option<Value> {
        let request = serde_json::to_vec(&json!({"text":text,"lang":language})).ok()?;
        let mut output = Vec::new();
        unsafe {
            ((*self.api).translate)(
                self.raw,
                Bytes::borrowed(&request),
                modules::collect,
                (&mut output as *mut Vec<u8>).cast(),
            );
        }
        let result: Value = serde_json::from_slice(&output).ok()?;
        result.get("text")?.as_str()?;
        Some(result)
    }
}

impl Drop for Translator {
    fn drop(&mut self) {
        unsafe { ((*self.api).close)(self.raw) }
    }
}
