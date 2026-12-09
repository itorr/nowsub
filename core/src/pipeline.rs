//! 音频输入 → VAD → 语音识别 → WebSocket 的状态机。
//!
//! 用 sherpa VAD 的分段能力切 final：VAD 完结一段 → 跑识别发 final（带 t0/dur）。
//! 说话期间每 interim_every_ms 把当前缓冲整体跑一次识别，发 transient interim。
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::cli::{Args, LIVE_LANGUAGES};
use crate::segmentation::Segmentation;
use crate::ws::{Broadcast, LanguageSelection, LanguageState, WsHandle};
use crate::{
    audio::InputModule,
    recognition::{Caption, Recognizer, RecognizerModule, Translator},
    vad,
};
use crate::{control::Command, input_control::Inputs};
use sherpa_onnx::LinearResampler;

const WINDOW: usize = 512; // silero v5 @16k 固定窗口，别改

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn rms_ok(samples: &[f32], min_rms: f32) -> bool {
    if min_rms <= 0.0 || samples.is_empty() {
        return true;
    }
    let sumsq: f64 = samples.iter().map(|&s| (s as f64) * (s as f64)).sum();
    let rms = (sumsq / samples.len() as f64).sqrt();
    rms as f32 >= min_rms
}

fn effective_char_count(text: &str) -> usize {
    text.chars().filter(|c| c.is_alphanumeric()).count()
}

fn early_boundary(
    text: &str,
    text_chars: usize,
    ends_sentence: bool,
    options: Segmentation,
) -> Option<usize> {
    if options.text_chars == 0 || text_chars <= options.text_chars {
        return None;
    }
    text.char_indices()
        .rev()
        .find(|(_, c)| match c {
            '，' | ',' => options.comma,
            '。' | '．' | '.' | '！' | '!' | '？' | '?' => options.sentence_end,
            _ => false,
        })
        .map(|(i, c)| i + c.len_utf8())
        .or_else(|| {
            // SenseVoice removes trailing periods from the displayed text.
            if !ends_sentence {
                return None;
            }
            let enabled = match text.trim_end().chars().last()? {
                '，' | ',' | '、' | '；' | ';' | '：' | ':' => options.comma,
                _ => options.sentence_end,
            };
            enabled.then_some(text.len())
        })
}

pub fn run(
    args: &Args,
    ws: WsHandle,
    stop: Arc<AtomicBool>,
    language: Option<&LanguageSelection>,
    commands: Option<std::sync::mpsc::Receiver<Command>>,
    ready: impl FnOnce(),
) -> anyhow::Result<()> {
    use nowsub_state::log;
    let engine = match args.recognizer.as_str() {
        "sensevoice" => "sensevoice",
        "volcengine" => "volcengine",
        "tencent" => "tencent",
        _ => "custom",
    };
    log::info("recognition", format_args!("loading engine={engine}"));
    // 模型先加载（慢），再开麦克风
    let settings_path = std::env::var_os("NOWSUB_DESKTOP_SEGMENTATION_STATE")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute());
    let mut options = settings_path
        .as_deref()
        .and_then(Segmentation::load)
        .unwrap_or(Segmentation {
            text_chars: args.max_text_chars,
            interim_ms: args.interim_every_ms,
            min_rms: f64::from(args.min_rms),
            ..Segmentation::default()
        });
    let mut vad_timing = if settings_path.is_some() {
        vad::Timing::from(options)
    } else {
        vad::Timing {
            silence_ms: args.silence_ms,
            min_speech_ms: args.min_speech_ms,
            max_speech_ms: args.max_speech_ms,
            threshold: args.vad_threshold,
        }
    };
    let mut vad = vad::create(args, vad_timing)?;
    let recognizer = Arc::new(RecognizerModule::load(args)?);
    let mut translator = Translator::load(args)?;
    let mut translation_target = args
        .target_language
        .clone()
        .unwrap_or_else(|| "auto".into());
    let load_translator = |target: &str, direction: &str| {
        Translator::open(
            args,
            args.translator.as_deref().unwrap_or("local"),
            target,
            Some(direction),
        )
    };
    let mut finals = 0_u64;
    let mut unavailable = 0_u64;
    let mut reported = None::<Instant>;
    let mut send = |mut caption: Broadcast,
                language,
                translator: Option<&Translator>,
                direction: &str| {
        let language_code = caption
            .lang
            .as_deref()
            .and_then(|lang| lang.split('-').next());
        let matching_directions = direction
            .split(',')
            .filter(|mode| {
                mode.split_once('-')
                    .is_none_or(|(source, _)| language_code == Some(source))
            })
            .count();
        if let Some(stage) = translator.filter(|_| matching_directions > 0) {
            let mut preview = caption.clone();
            preview.final_ = false;
            let mut pending = serde_json::json!({"pending": true});
            if matching_directions > 1 && args.translator.as_deref().unwrap_or("local") == "local" {
                pending["count"] = matching_directions.into();
            }
            preview.translation = Some(pending);
            ws.send(preview, language);
            if !caption.final_ && args.translator.is_none() {
                return;
            }
            caption.translation = stage
                .translate(&caption.text, caption.lang.as_deref())
                .or_else(|| Some(serde_json::json!({"unavailable": true})));
        }
        if caption.final_ {
            finals += 1;
            if caption.translation.as_ref().is_some_and(|item| item["unavailable"].as_bool() == Some(true)) {
                unavailable += 1;
            }
            if reported.is_none_or(|last| last.elapsed() >= Duration::from_secs(60)) {
                log::info("recognition", format_args!("activity finals={finals} translation_unavailable={unavailable}"));
                finals = 0;
                unavailable = 0;
                reported = Some(Instant::now());
            }
        }
        ws.send(caption, language);
    };
    let profiles = if language.is_some() {
        LIVE_LANGUAGES
            .iter()
            .map(|code| {
                let mut profile = args.clone();
                profile.lang = (*code).into();
                recognizer.create(&profile)
            })
            .collect::<anyhow::Result<Vec<_>>>()?
    } else {
        vec![recognizer.create(args)?]
    };
    log::info("recognition", format_args!("models_ready profiles={}", profiles.len()));
    ready();

    let language_state = || language.map(LanguageSelection::get);
    let local_recognizer = !matches!(args.recognizer.as_str(), "volcengine" | "tencent");
    // 云端引擎的 final 识别在独立线程中串行执行，采集和分段循环只负责排队。
    let mut local_profiles = None;
    let cloud = if local_recognizer {
        local_profiles = Some(profiles);
        None
    } else {
        Some(CloudRecognizer::spawn(profiles))
    };
    let transcribe = |samples: &[f32]| loop {
        let state = language_state();
        let index = state.map_or(0, LanguageState::index);
        let profiles = local_profiles.as_ref().expect("本机识别器已就绪");
        let result = profiles[index].transcribe(16000, samples);
        if state == language_state() || stop.load(Ordering::Relaxed) {
            break (state, result);
        }
    };

    let source = InputModule::load(args)?;
    let aud_io = if args.pcm_shared.is_none()
        && args.input.as_deref().is_none_or(|name| name == "device")
        && crate::modules::folder(args)?
            .join("modules/aud-io.in.nowsub")
            .is_file()
    {
        match InputModule::load_named(args, "aud-io") {
            Ok(module) => Some(module),
            Err(error) => {
                log::warn("input", "aud_io_module_unavailable");
                eprintln!("[audio] {error:#}");
                None
            }
        }
    } else {
        None
    };
    let watch = aud_io.as_ref().and_then(InputModule::watch);
    let initial = args
        .input_config
        .clone()
        .or_else(|| args.pcm_shared.clone())
        .unwrap_or_else(|| {
            if args.input.as_deref().is_none_or(|name| name == "device") {
                if args.device.is_empty() { "default".into() } else { format!("match:{}", args.device) }
            } else {
                String::new()
            }
        });
    let choice_state = std::env::var_os("NOWSUB_DESKTOP_INPUT_STATE")
        .map(std::path::PathBuf::from)
        .filter(|state| state.is_absolute() && source.selectable());
    let mut inputs = Inputs::default();
    let waiting_for_choice = choice_state.as_deref().is_some_and(|state| {
        nowsub_state::get(state, nowsub_state::ONBOARDING_COMPLETE) == Some(serde_json::Value::Bool(false))
    });
    let mut input = if waiting_for_choice {
        None
    } else {
        let restored = choice_state.as_deref().and_then(|state| inputs.restore(state, &source, aud_io.as_ref()));
        let opened = restored.map_or_else(|| source.open(&initial), Ok).or_else(|error| {
            if choice_state.is_some() && args.input.as_deref().is_none_or(|name| name == "device") {
                source.open(crate::input_control::DEFAULT_OUTPUT)
            } else {
                Err(error)
            }
        });
        match opened {
            Ok(input) => {
                log::info("input", format_args!("opened shared_pcm={}", args.pcm_shared.is_some()));
                Some(input)
            }
            Err(error) if source.selectable() => {
                log::warn("input", "initial_open_failed awaiting_selection=true");
                eprintln!("[audio] {error:#}");
                None
            }
            Err(error) => return Err(error),
        }
    };
    let mut inputs_changed = false;
    let mut input_sample_rate = 0;
    let mut resampler: Option<LinearResampler> = None;

    log::info("recognition", "pipeline_ready");

    let mut buffer: Vec<f32> = Vec::new();
    let mut offset: usize = 0;
    let mut speech_started = false;
    let mut utt_start_wall_ms: i64 = 0;
    let mut last_interim = Instant::now();
    let mut interim_language = language_state();

    let input_wait = Duration::from_millis(if commands.is_some() { 20 } else { 200 });
    let mut next_shared_scan = Instant::now();
    let mut next_settings_read = Instant::now();
    let mut last_resync = None::<Instant>;

    loop {
        if stop.load(Ordering::SeqCst) {
            break;
        }
        // 云端识别结果由独立线程完成，这里只负责按到达顺序发送。
        if let Some(cloud) = &cloud {
            for done in cloud.done.try_iter() {
                if let Some(p) = done.caption {
                    send(
                        Broadcast {
                            translation: None,
                            text: p.text,
                            lang: p.lang,
                            final_: true,
                            emotion: p.emotion,
                            event: p.event,
                            t0: Some(done.t0),
                            dur: Some(done.dur),
                        },
                        done.state,
                        translator.as_ref(),
                        &translation_target,
                    );
                }
            }
        }
        let mut input_reset = false;
        if aud_io.is_some() && (watch.as_ref().is_some_and(|watch| watch.take_changed())
            || Instant::now() >= next_shared_scan)
        {
            let (devices_changed, stream_changed) = inputs.refresh_shared(
                &source, aud_io.as_ref(), &mut input, choice_state.is_some(),
            );
            inputs_changed |= devices_changed;
            input_reset = stream_changed;
            next_shared_scan = Instant::now() + Duration::from_secs(1);
        }

        if let Some(request) = commands.as_ref().and_then(|queue| queue.try_recv().ok()) {
            match request {
                Command::Input(request) => {
                    input_reset |= inputs.apply(request, &source, aud_io.as_ref(), &mut input, choice_state.as_deref());
                }
                Command::Translation(request) => {
                    request.apply(&mut translator, &mut translation_target, load_translator)
                }
            }
        }
        if input_reset {
            inputs_changed = true;
            input_sample_rate = 0;
            buffer.clear();
            offset = 0;
            speech_started = false;
            vad.reset();
        }
        let mut replayed_utterance = false;
        if let Some(path) = settings_path.as_deref().filter(|_| Instant::now() >= next_settings_read) {
            next_settings_read = Instant::now() + Duration::from_millis(100);
            if let Some(saved) = Segmentation::load(path) {
                let timing = vad::Timing::from(saved);
                if timing != vad::Timing::from(options) && timing != vad_timing {
                    match vad::create(args, timing) {
                        Ok(next) => {
                            vad = next;
                            vad_timing = timing;
                            // Re-feed the current audio using the new detector without
                            // stopping input or rebuilding the recognition profiles.
                            replayed_utterance = speech_started;
                            speech_started = false;
                            offset = 0;
                        }
                        Err(error) => log::warn("recognition", format_args!("segmentation_timing_failed {error}")),
                    }
                }
                options = saved;
            }
        }
        if inputs_changed && ws.send_inputs(inputs.snapshot(&input, None)) {
            inputs_changed = false;
        }
        let Some(stream) = input.as_ref() else {
            std::thread::sleep(input_wait);
            continue;
        };
        match stream.recv_timeout(input_wait) {
            Ok(chunk) => {
                if chunk.discontinuity || chunk.sample_rate != input_sample_rate {
                    if input_sample_rate == 0 || last_resync.is_none_or(|last| last.elapsed() >= Duration::from_secs(15)) {
                        log::info("input", format_args!("stream_format previous_hz={input_sample_rate} sample_rate_hz={}", chunk.sample_rate));
                        last_resync = Some(Instant::now());
                    }
                    input_sample_rate = chunk.sample_rate;
                    resampler = if input_sample_rate != 16000 {
                        Some(
                            LinearResampler::create(input_sample_rate, 16000)
                                .expect("创建重采样器失败"),
                        )
                    } else {
                        None
                    };
                    buffer.clear();
                    offset = 0;
                    speech_started = false;
                    replayed_utterance = false;
                    vad.reset();
                }
                if let Some(ref r) = resampler {
                    let resampled = r.resample(&chunk.samples, false);
                    buffer.extend_from_slice(&resampled);
                } else {
                    buffer.extend_from_slice(&chunk.samples);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                log::warn("input", format_args!("stream_disconnected selectable={}", source.selectable()));
                if source.selectable() {
                    input = None;
                    inputs_changed = true;
                    continue;
                }
                break;
            }
        }

        // 按 512 喂 VAD
        while offset + WINDOW <= buffer.len() {
            vad.accept_waveform(&buffer[offset..offset + WINDOW]);
            if !speech_started && vad.detected() {
                speech_started = true;
                if !replayed_utterance {
                    utt_start_wall_ms = now_ms();
                    last_interim = Instant::now();
                    interim_language = language_state();
                }
            }
            offset += WINDOW;
        }

        // 未进入说话且缓冲过大 → 丢掉前面的静音，控制内存与 interim 计算量
        if !speech_started && buffer.len() > 10 * WINDOW {
            let keep_from = buffer.len() - 10 * WINDOW;
            buffer.drain(0..keep_from);
            offset = offset.saturating_sub(keep_from);
        }

        // interim：说话期间周期性整体重算
        let mut forced_text_cut: Option<Vec<f32>> = None;
        let elapsed_ms = if speech_started { now_ms().saturating_sub(utt_start_wall_ms) } else { 0 };
        let interim_due = local_recognizer && options.interim_ms != 0
            && (last_interim.elapsed() >= Duration::from_millis(options.interim_ms)
                || interim_language != language_state());
        let time_cut = local_recognizer && (settings_path.is_some() || interim_due)
            && vad_timing.max_speech_ms > 0 && elapsed_ms >= vad_timing.max_speech_ms as i64
            && vad.is_empty();
        if speech_started && (time_cut || interim_due) && rms_ok(&buffer, options.min_rms as f32)
        {
            let (decoded_language, result) = transcribe(&buffer);
            interim_language = decoded_language;
            if let Some(p) = result {
                let text_chars = effective_char_count(&p.text);
                let boundary = (options.interim_ms != 0)
                    .then(|| early_boundary(&p.text, text_chars, p.ends_sentence, options))
                    .flatten();
                let sentence_cut = boundary.is_some();
                let should_cut = sentence_cut || time_cut;
                if should_cut {
                    let mut final_p = p.clone();
                    let retained_audio = if let Some(cut_at) = boundary {
                        final_p.text.truncate(cut_at);
                        let prefix_chars = effective_char_count(&final_p.text);
                        let split_at =
                            buffer.len().saturating_mul(prefix_chars) / text_chars.max(1);
                        // Keep a small overlap so speech immediately after punctuation is not lost.
                        let tail_from = split_at.saturating_sub(options.overlap_ms as usize * 16);
                        buffer[tail_from..].to_vec()
                    } else {
                        Vec::new()
                    };
                    send(
                        Broadcast {
                            translation: None,
                            text: final_p.text,
                            lang: final_p.lang,
                            final_: true,
                            emotion: final_p.emotion,
                            event: final_p.event,
                            t0: Some(utt_start_wall_ms),
                            dur: Some(elapsed_ms),
                        },
                        decoded_language,
                        translator.as_ref(),
                        &translation_target,
                    );
                    forced_text_cut = Some(retained_audio);
                } else {
                    send(
                        Broadcast {
                            translation: None,
                            text: p.text,
                            lang: p.lang,
                            final_: false,
                            emotion: p.emotion,
                            event: p.event,
                            t0: None,
                            dur: None,
                        },
                        decoded_language,
                        translator.as_ref(),
                        &translation_target,
                    );
                }
            }
            last_interim = Instant::now();
        }
        if time_cut && settings_path.is_some() && forced_text_cut.is_none() {
            forced_text_cut = Some(Vec::new());
        }

        if let Some(retained_audio) = forced_text_cut {
            buffer = retained_audio;
            offset = 0;
            speech_started = false;
            vad.reset();
            continue;
        }

        // final：处理 VAD 已完结的语音段
        let mut got_segment = false;
        while !vad.is_empty() {
            got_segment = true;
            if let Some(segment) = vad.front() {
                let seg_samples = segment.samples().to_vec();
                vad.pop();

                let dur = (seg_samples.len() as f64 / 16000.0 * 1000.0) as i64;
                if dur >= vad_timing.min_speech_ms as i64 && rms_ok(&seg_samples, options.min_rms as f32) {
                    if local_recognizer {
                        if let (decoded_language, Some(p)) = transcribe(&seg_samples) {
                            send(
                                Broadcast {
                                    translation: None,
                                    text: p.text,
                                    lang: p.lang,
                                    final_: true,
                                    emotion: p.emotion,
                                    event: p.event,
                                    t0: Some(utt_start_wall_ms),
                                    dur: Some(dur),
                                },
                                decoded_language,
                                translator.as_ref(),
                                &translation_target,
                            );
                        }
                    } else if let Some(cloud) = &cloud {
                        let state = language_state();
                        cloud.submit(RecognitionJob {
                            index: state.map_or(0, LanguageState::index),
                            samples: seg_samples,
                            t0: utt_start_wall_ms,
                            dur,
                            state,
                        });
                    }
                }
            } else {
                vad.pop();
            }
        }
        if got_segment {
            buffer.clear();
            offset = 0;
            speech_started = false;
        }
    }

    log::info("recognition", format_args!("pipeline_stopped finals_since_report={finals} translation_unavailable={unavailable}"));
    Ok(())
}

struct RecognitionJob {
    index: usize,
    samples: Vec<f32>,
    t0: i64,
    dur: i64,
    state: Option<LanguageState>,
}

struct RecognitionDone {
    caption: Option<Caption>,
    t0: i64,
    dur: i64,
    state: Option<LanguageState>,
}

/// 云端识别的工作线程：模块的 decode 是同步 HTTP/WebSocket 调用，放到独立线程后
/// 采集和 VAD 循环不会被网络等待堵住。请求按 FIFO 串行处理，结果顺序与字幕顺序一致。
struct CloudRecognizer {
    jobs: Sender<RecognitionJob>,
    done: Receiver<RecognitionDone>,
}

impl CloudRecognizer {
    fn spawn(profiles: Vec<Recognizer>) -> Self {
        let (jobs, job_rx) = std::sync::mpsc::channel::<RecognitionJob>();
        let (done_tx, done) = std::sync::mpsc::channel::<RecognitionDone>();
        std::thread::spawn(move || {
            while let Ok(job) = job_rx.recv() {
                let result = RecognitionDone {
                    caption: profiles[job.index].transcribe(16000, &job.samples),
                    t0: job.t0,
                    dur: job.dur,
                    state: job.state,
                };
                if done_tx.send(result).is_err() {
                    break;
                }
            }
        });
        Self { jobs, done }
    }

    fn submit(&self, job: RecognitionJob) {
        let _ = self.jobs.send(job);
    }
}

#[cfg(test)]
mod tests {
    use super::{early_boundary, effective_char_count, Segmentation};

    #[test]
    fn effective_chars_ignore_spaces_and_punctuation() {
        assert_eq!(effective_char_count("你好，world 123！"), 10);
    }

    #[test]
    fn soft_boundary_searches_back_from_the_end() {
        let text = "问情像是放纵的纸，你可知道这样会让我";
        let cut = early_boundary(text, effective_char_count(text), false, Segmentation::default()).unwrap();
        assert_eq!(&text[..cut], "问情像是放纵的纸，");
    }

    #[test]
    fn early_boundary_respects_threshold_and_punctuation_choices() {
        let mut options = Segmentation { text_chars: 6, ..Segmentation::default() };
        let text = "您好。今天，继续。";
        assert_eq!(early_boundary(text, effective_char_count(text), true, options), None);
        options.text_chars = 5;
        options.comma = false;
        assert_eq!(early_boundary("您好。今天，继续", 6, false, options), Some("您好。".len()));
        assert_eq!(early_boundary("您好今天继续，", 6, true, options), None);
        assert_eq!(early_boundary("您好今天继续", 6, true, options), Some("您好今天继续".len()));
        options.comma = true;
        options.sentence_end = false;
        assert_eq!(early_boundary(text, 6, true, options), Some("您好。今天，".len()));
        assert_eq!(early_boundary("您好今天继续", 6, true, options), None);
        options.text_chars = 0;
        assert_eq!(early_boundary(text, 6, true, options), None);
    }
}
