//! 设备采集：打开麦克风或 Windows 输出回环，下混单声道 f32，经通道送出。
//! 重采样到 16k 在 pipeline 里用 sherpa 的 LinearResampler 做。对应原 audio.py。
use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample, StreamConfig};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use nowsub_module_api::AudioChunk;

pub struct AudioStream {
    // 必须持有底层 stream/reader；drop 即停止采集线程。
    pub guard: cpal::Stream,
    pub rx: Receiver<AudioChunk>,
    pub name: String,
}

/// 索引和设备名一起校验，枚举变化时拒绝失效选择。
pub fn devices() -> Result<Vec<(String, String)>> {
    let host = cpal::default_host();
    let inputs = host
        .input_devices()?
        .enumerate()
        .filter_map(|(index, device)| {
            let name = device.name().ok()?;
            Some((format!("{index}:{name}"), name))
        });
    #[cfg(target_os = "windows")]
    let inputs = inputs
        .chain(host.default_output_device().and_then(|device| {
            Some(("loopback:default".into(), device.name().ok()?))
        }))
        .chain(host.output_devices()?
            .enumerate()
            .filter_map(|(index, device)| {
                let name = device.name().ok()?;
                Some((format!("loopback:{index}:{name}"), name))
            }));
    Ok(inputs.collect())
}

pub fn open_exact(id: &str) -> Result<AudioStream> {
    if id == "default" {
        return open("");
    }
    #[cfg(target_os = "windows")]
    if id == "loopback:default" {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| anyhow!("没有可用的系统输出设备"))?;
        return open_device(&device, true);
    }
    let loopback = id.strip_prefix("loopback:");
    let (index, name) = loopback
        .unwrap_or(id)
        .split_once(':')
        .ok_or_else(|| anyhow!("无效设备"))?;
    let index = index.parse()?;
    let host = cpal::default_host();
    let device = if loopback.is_some() {
        #[cfg(not(target_os = "windows"))]
        return Err(anyhow!("当前系统不支持输出回环"));
        #[cfg(target_os = "windows")]
        host.output_devices()?.nth(index)
    } else {
        host.input_devices()?.nth(index)
    };
    let device = device.ok_or_else(|| anyhow!("设备已移除"))?;
    if device.name()? != name {
        return Err(anyhow!("设备列表已变化"));
    }
    open_device(&device, loopback.is_some())
}

/// 按名字子串找设备；找不到则回退默认输入设备（保证「任意 Windows 都能跑」）。
fn pick_device(host: &cpal::Host, substr: &str) -> Result<cpal::Device> {
    let needle = substr.to_lowercase();
    if !needle.is_empty() {
        for device in host.input_devices()? {
            if let Ok(name) = device.name() {
                if name.to_lowercase().contains(&needle) {
                    return Ok(device);
                }
            }
        }
        eprintln!("[audio] 未找到含 \"{substr}\" 的输入设备，回退系统默认输入设备");
    }
    host.default_input_device()
        .ok_or_else(|| anyhow!("没有任何可用输入设备"))
}

/// 打开麦克风，返回流 + 接收通道 + 采样率。
pub fn open(device_substr: &str) -> Result<AudioStream> {
    let host = cpal::default_host();
    let device = pick_device(&host, device_substr)?;
    open_device(&device, false)
}

fn open_device(device: &cpal::Device, loopback: bool) -> Result<AudioStream> {
    let device_name = device.name().unwrap_or_else(|_| "<unknown>".into());

    // WASAPI 在输出端点上创建输入流时使用回环模式，格式取自输出端点。
    let supported = if loopback {
        device.default_output_config()?
    } else {
        device.default_input_config()?
    };
    let config = supported.config();
    let sample_format = supported.sample_format();
    let channels = config.channels as usize;
    let mic_sample_rate = config.sample_rate.0 as i32;

    eprintln!(
        "[audio] using \"{device_name}\" @ {mic_sample_rate}Hz ({sample_format:?}, {channels}ch) → 16000Hz mono"
    );

    let (tx, rx) = channel::<AudioChunk>();
    let stream = match sample_format {
        SampleFormat::F32 => build_stream::<f32>(device, &config, tx),
        SampleFormat::F64 => build_stream::<f64>(device, &config, tx),
        SampleFormat::I8 => build_stream::<i8>(device, &config, tx),
        SampleFormat::I16 => build_stream::<i16>(device, &config, tx),
        SampleFormat::I24 => build_stream::<cpal::I24>(device, &config, tx),
        SampleFormat::I32 => build_stream::<i32>(device, &config, tx),
        SampleFormat::I64 => build_stream::<i64>(device, &config, tx),
        SampleFormat::U8 => build_stream::<u8>(device, &config, tx),
        SampleFormat::U16 => build_stream::<u16>(device, &config, tx),
        SampleFormat::U32 => build_stream::<u32>(device, &config, tx),
        SampleFormat::U64 => build_stream::<u64>(device, &config, tx),
        other => return Err(anyhow!("不支持的采样格式: {other:?}")),
    }?;
    stream.play()?;

    Ok(AudioStream {
        guard: stream,
        rx,
        name: device_name,
    })
}

fn build_stream<T: SizedSample>(
    device: &cpal::Device,
    config: &StreamConfig,
    tx: Sender<AudioChunk>,
) -> Result<cpal::Stream, cpal::BuildStreamError>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels);
    let sample_rate = config.sample_rate.0 as i32;
    device.build_input_stream(
        config,
        move |data: &[T], info| {
            let timestamp = info.timestamp();
            let age = timestamp.callback.duration_since(&timestamp.capture).unwrap_or_default();
            send_mono(&tx, data, channels, sample_rate, age, f32::from_sample);
        },
        |error| eprintln!("[audio] stream error: {error:?}"),
        None,
    )
}

/// 下混单声道并送出
fn send_mono<T: Copy>(
    tx: &Sender<AudioChunk>,
    data: &[T],
    channels: usize,
    sample_rate: i32,
    age: Duration,
    conv: impl Fn(T) -> f32,
) {
    if data.is_empty() || channels == 0 {
        return;
    }
    let duration = Duration::from_secs_f64((data.len() / channels) as f64 / sample_rate as f64);
    let captured_at = Instant::now().checked_sub(age.max(duration));
    let mono: Vec<f32> = data
        .chunks(channels)
        .map(|frame| {
            let sum: f32 = frame.iter().map(|&s| conv(s)).sum();
            sum / channels as f32
        })
        .collect();
    let _ = tx.send(AudioChunk {
        samples: mono,
        sample_rate,
        discontinuity: false,
        captured_at,
    });
}

#[test]
fn preserves_mono_and_averages_stereo_frames() {
    let (tx, rx) = channel();
    let samples = [-0.75_f32, 0.25, 0.5, 0.0];
    let delay = Duration::from_millis(70);
    send_mono(&tx, &samples, 1, 48_000, delay, |s| s);
    let mono = rx.try_recv().unwrap();
    assert_eq!(mono.samples, samples);
    assert_eq!(mono.sample_rate, 48_000);
    assert!(!mono.discontinuity);
    assert!(mono.captured_at.unwrap().elapsed() >= delay);

    send_mono(&tx, &samples, 2, 48_000, Duration::ZERO, |s| s);
    assert_eq!(rx.try_recv().unwrap().samples, [-0.25, 0.25]);
}
