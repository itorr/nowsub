//! 本机语音识别服务。

mod audio;
mod caption_style;
mod cli;
mod control;
pub mod dsp;
pub mod segmentation;
mod input_control;
mod modules;
mod pipeline;
mod recognition;
mod vad;
mod ws;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clap::Parser;
pub use input_control::audcore_source;
use cli::Args;

pub fn run(args: impl IntoIterator<Item = std::ffi::OsString>) -> anyhow::Result<()> {
    let args = Args::try_parse_from(args).unwrap_or_else(|error| {
        use clap::error::ErrorKind;
        if !matches!(error.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
            nowsub_state::log::warn("lifecycle", format_args!("invalid_arguments kind={:?}", error.kind()));
        }
        error.exit()
    });

    if args.list_devices {
        let devices = audio::InputModule::load(&args)?.list()?;
        nowsub_state::log::info("input", format_args!("devices_listed count={}", devices.len()));
        for (id, name) in devices {
            println!("{id}\t{name}");
        }
        return Ok(());
    }

    if let Some(wav) = args.test_wav.clone() {
        nowsub_state::log::info("recognition", "offline_test_started");
        let result = test_wav(&args, &wav);
        if result.is_ok() {
            nowsub_state::log::info("recognition", "offline_test_complete");
        }
        return result;
    }

    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        ctrlc::set_handler(move || {
            stop.store(true, Ordering::SeqCst);
            nowsub_state::log::info("lifecycle", "shutdown_signal");
            eprintln!("\n收到退出信号，程序退出。");
        })?;
    }

    let language = args
        .live_language
        .then(|| Arc::new(ws::LanguageSelection::new(&args.sv_language())));
    let (command_tx, command_rx) = std::sync::mpsc::sync_channel(control::QUEUE_CAP);
    let (ws, port, server) = ws::serve(
        args.channel.clone(),
        stop.clone(),
        language.clone(),
        Some(command_tx),
        args.port,
    )?;
    let result = pipeline::run(&args, ws, stop.clone(), language.as_deref(), Some(command_rx), || {
        if std::env::var_os("NOWSUB_NOTIFY_READY").is_some() {
            use std::io::Write;
            let mut output = std::io::stdout().lock();
            let _ = writeln!(output, "NOWSUB_READY {port}").and_then(|_| output.flush());
        }
    });
    stop.store(true, Ordering::SeqCst);
    server.join().map_err(|_| anyhow::anyhow!("字幕服务线程异常退出"))?;
    result
}

/// 离线自检：读 wav 跑一次识别，打印结果后退出。不需要麦克风/WS。
fn test_wav(args: &Args, path: &str) -> anyhow::Result<()> {
    use anyhow::anyhow;
    let plugin = recognition::RecognizerModule::load(args)?;
    let rec = plugin.create(args)?;
    let wave = sherpa_onnx::Wave::read(path).ok_or_else(|| anyhow!("读取 wav 失败: {path}"))?;
    let sr = wave.sample_rate();
    let n = wave.samples().len();
    eprintln!("[test] wav={path}  sample_rate={sr}  samples={n}");
    match rec.transcribe(sr, wave.samples()) {
        Some(p) => {
            let lang = p.lang.as_deref().unwrap_or("?");
            println!("[{lang}] {}", p.text);
            if let Some(e) = &p.emotion {
                println!("  emotion: {e}");
            }
            if let Some(e) = &p.event {
                println!("  event:   {e}");
            }
        }
        None => println!("(空结果)"),
    }
    Ok(())
}
