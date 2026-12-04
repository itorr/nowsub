//! 腾讯云一句话识别（SentenceRecognition）的 NowSub 识别模块。
//!
//! core 按 VAD 切出的一段 16 kHz 单声道音频会整段提交，接口单次上限 60 秒。
//! 凭据由桌面端从设置读出后通过环境变量注入，模块本身不读写设置文件。

mod sign;

use anyhow::{bail, Context, Result};
use base64::Engine as _;
use nowsub_module_api::{AsrApi, Bytes, Emit, Handle, ABI};
use serde::{Deserialize, Serialize};
use std::{
    env,
    mem::size_of,
    ptr, slice,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const ENDPOINT: &str = "https://asr.tencentcloudapi.com/";
const HOST: &str = "asr.tencentcloudapi.com";
const SERVICE: &str = "asr";
const ACTION: &str = "SentenceRecognition";
const API_VERSION: &str = "2019-06-14";
const CONTENT_TYPE: &str = "application/json; charset=utf-8";
const SAMPLE_RATE: u32 = 16_000;
const MAX_SAMPLES: usize = SAMPLE_RATE as usize * 60;
const MAX_AUDIO_BYTES: usize = 3 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const RETRY_DELAY: Duration = Duration::from_secs(3);
const SECRET_ID_ENV: &str = "NOWSUB_TENCENT_SECRET_ID";
const SECRET_KEY_ENV: &str = "NOWSUB_TENCENT_SECRET_KEY";

#[derive(Deserialize)]
struct Config {
    language: String,
    use_itn: bool,
}

#[derive(Clone, Copy)]
struct Language {
    tag: Option<&'static str>,
    engine: &'static str,
}

fn selected_language(language: &str) -> Result<Language> {
    Ok(match language {
        "auto" | "mixed" => Language {
            tag: None,
            engine: "16k_zh",
        },
        "zh" => Language {
            tag: Some("zh"),
            engine: "16k_zh",
        },
        "ja" => Language {
            tag: Some("ja"),
            engine: "16k_ja",
        },
        "yue" => Language {
            tag: Some("yue"),
            engine: "16k_yue",
        },
        "en" => Language {
            tag: Some("en"),
            engine: "16k_en",
        },
        "ko" => Language {
            tag: Some("ko"),
            engine: "16k_ko",
        },
        _ => bail!("腾讯云不支持该识别语言"),
    })
}

#[derive(Serialize)]
struct Caption<'a> {
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<&'static str>,
    ends_sentence: bool,
}

struct Session {
    secret_id: String,
    secret_key: String,
    language: Language,
    use_itn: bool,
    retry_at: Option<Instant>,
}

fn credential(name: &str) -> Result<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .with_context(|| format!("需设置 {name}"))
}

fn pcm16(samples: &[f32]) -> Vec<u8> {
    let mut pcm = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let sample = (sample.clamp(-1.0, 1.0) * 32768.0).round() as i16;
        pcm.extend_from_slice(&sample.to_le_bytes());
    }
    pcm
}

fn parse_response(value: &serde_json::Value) -> Result<Option<String>> {
    let response = value
        .get("Response")
        .context("腾讯云响应缺少 Response")?;
    if let Some(error) = response.get("Error") {
        let code = error.get("Code").and_then(|value| value.as_str()).unwrap_or("");
        let message = error
            .get("Message")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        bail!("腾讯云识别失败 {code}: {message}");
    }
    let text = response
        .get("Result")
        .and_then(|value| value.as_str())
        .unwrap_or("")
        .trim();
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

fn ends_sentence(text: &str) -> bool {
    text.ends_with(['。', '！', '？', '.', '!', '?'])
}

impl Session {
    fn create(config: Config) -> Result<Self> {
        Ok(Self {
            secret_id: credential(SECRET_ID_ENV)?,
            secret_key: credential(SECRET_KEY_ENV)?,
            language: selected_language(&config.language)?,
            use_itn: config.use_itn,
            retry_at: None,
        })
    }

    fn transcribe(&self, pcm: &[u8]) -> Result<Option<String>> {
        let body = serde_json::to_vec(&serde_json::json!({
            "EngSerViceType": self.language.engine,
            "SourceType": 1,
            "VoiceFormat": "pcm",
            "Data": base64::engine::general_purpose::STANDARD.encode(pcm),
            "DataLen": pcm.len(),
            "ConvertNumMode": if self.use_itn { 1 } else { 0 },
            "WordInfo": 0,
        }))?;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("系统时间早于 1970 年")?
            .as_secs();
        let authorization = sign::authorization(&sign::Request {
            secret_id: &self.secret_id,
            secret_key: &self.secret_key,
            timestamp,
            service: SERVICE,
            host: HOST,
            action: "sentencerecognition",
            content_type: CONTENT_TYPE,
            payload: &body,
        });
        let timestamp_text = timestamp.to_string();
        let agent = ureq::AgentBuilder::new().timeout(REQUEST_TIMEOUT).build();
        let response = agent
            .post(ENDPOINT)
            .set("Content-Type", CONTENT_TYPE)
            .set("X-TC-Action", ACTION)
            .set("X-TC-Version", API_VERSION)
            .set("X-TC-Timestamp", &timestamp_text)
            .set("Authorization", &authorization)
            .send_bytes(&body);
        let response = match response {
            Ok(response) => response,
            Err(ureq::Error::Status(_, response)) => response,
            Err(error) => return Err(error).context("连接腾讯云失败"),
        };
        let text = response.into_string().context("读取腾讯云响应失败")?;
        let value = serde_json::from_str(&text).context("腾讯云响应不是 JSON")?;
        parse_response(&value)
    }
}

unsafe extern "C" fn open(config: Bytes) -> Handle {
    let session = serde_json::from_slice(config.as_slice())
        .context("腾讯云识别配置无效")
        .and_then(Session::create);
    match session {
        Ok(session) => Box::into_raw(Box::new(session)).cast(),
        Err(error) => {
            eprintln!("[tencent] {error}");
            ptr::null_mut()
        }
    }
}

unsafe extern "C" fn close(handle: Handle) {
    if !handle.is_null() {
        drop(Box::from_raw(handle.cast::<Session>()));
    }
}

unsafe extern "C" fn decode(
    handle: Handle,
    samples: *const f32,
    frames: usize,
    rate: u32,
    emit: Emit,
    context: Handle,
) -> i32 {
    if handle.is_null() || samples.is_null() || rate != SAMPLE_RATE || frames > MAX_SAMPLES {
        return -1;
    }
    if frames == 0 {
        return 0;
    }
    let session = &mut *handle.cast::<Session>();
    if session.retry_at.is_some_and(|time| time > Instant::now()) {
        return -1;
    }
    let pcm = pcm16(slice::from_raw_parts(samples, frames));
    if pcm.is_empty() {
        return 0;
    }
    if pcm.len() > MAX_AUDIO_BYTES {
        return -1;
    }
    let text = match session.transcribe(&pcm) {
        Ok(text) => {
            session.retry_at = None;
            text
        }
        Err(error) => {
            session.retry_at = Some(Instant::now() + RETRY_DELAY);
            // 错误链可能含网络响应内容，只记录最外层错误。
            eprintln!("[tencent] {error}");
            return -1;
        }
    };
    let Some(text) = text else {
        return 0;
    };
    let caption = Caption {
        text: &text,
        lang: session.language.tag,
        ends_sentence: ends_sentence(&text),
    };
    let Ok(json) = serde_json::to_vec(&caption) else {
        return -1;
    };
    emit(context, Bytes::borrowed(&json));
    1
}

static API: AsrApi = AsrApi {
    size: size_of::<AsrApi>(),
    abi: ABI,
    open,
    close,
    decode,
};

#[no_mangle]
pub extern "C" fn nowsub_asr_v1() -> *const AsrApi {
    &API
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_map_to_sentence_recognition_engines() {
        let cases = [
            ("auto", None, "16k_zh"),
            ("mixed", None, "16k_zh"),
            ("zh", Some("zh"), "16k_zh"),
            ("ja", Some("ja"), "16k_ja"),
            ("yue", Some("yue"), "16k_yue"),
            ("en", Some("en"), "16k_en"),
            ("ko", Some("ko"), "16k_ko"),
        ];
        for (language, tag, engine) in cases {
            let selected = selected_language(language).unwrap();
            assert_eq!(selected.tag, tag);
            assert_eq!(selected.engine, engine);
        }
        assert!(selected_language("fr").is_err());
    }

    #[test]
    fn pcm_is_little_endian_and_clamped() {
        assert_eq!(pcm16(&[]), Vec::<u8>::new());
        assert_eq!(pcm16(&[0.0]), vec![0x00, 0x00]);
        assert_eq!(pcm16(&[1.0]), vec![0xff, 0x7f]);
        assert_eq!(pcm16(&[-1.0]), vec![0x00, 0x80]);
        assert_eq!(pcm16(&[2.0, -2.0]), vec![0xff, 0x7f, 0x00, 0x80]);
    }

    #[test]
    fn response_parses_result_and_errors() {
        let ok: serde_json::Value = serde_json::from_str(
            r#"{"Response":{"Result":"你好。","RequestId":"x"}}"#,
        )
        .unwrap();
        assert_eq!(parse_response(&ok).unwrap().as_deref(), Some("你好。"));

        let empty: serde_json::Value =
            serde_json::from_str(r#"{"Response":{"Result":"","RequestId":"x"}}"#).unwrap();
        assert_eq!(parse_response(&empty).unwrap(), None);

        let error: serde_json::Value = serde_json::from_str(
            r#"{"Response":{"Error":{"Code":"FailedOperation.UserHasNoFreeAmount","Message":"资源包耗尽"}}}"#,
        )
        .unwrap();
        assert!(parse_response(&error).is_err());
    }
}
