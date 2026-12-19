//! AudioCore PCM 共享内存 ABI v1 的只读消费者。
//! 映射不存在或写入者超过 5 秒不再推进时，关闭旧映射并每 5 秒重新探测。

use anyhow::{anyhow, Result};
use nowsub_module_api::AudioChunk;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const RETRY_DELAY: Duration = Duration::from_secs(5);

pub struct SharedPcmReader {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for SharedPcmReader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn open(name: &str, tx: Sender<AudioChunk>) -> Result<SharedPcmReader> {
    let mapping_name = normalize_name(name)?;
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = stop.clone();
    let worker = thread::Builder::new()
        .name("pcm-shared-reader".into())
        .spawn(move || worker_loop(mapping_name, tx, worker_stop))?;
    Ok(SharedPcmReader {
        stop,
        worker: Some(worker),
    })
}

fn normalize_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.contains('\0') {
        return Err(anyhow!("共享内存名称不能为空或包含 NUL"));
    }
    if name.starts_with("Local\\AudioCorePCM_") {
        return Ok(name.to_string());
    }
    if name
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        return Ok(format!("Local\\AudioCorePCM_{name}"));
    }
    Err(anyhow!(
        "PCM 共享名称应为 Local\\AudioCorePCM_<名称>，名称仅允许 A-Z0-9"
    ))
}

#[cfg(windows)]
fn worker_loop(mapping_name: String, tx: Sender<AudioChunk>, stop: Arc<AtomicBool>) {
    use windows_impl::{consume_mapping, Mapping};

    let mut waiting_logged = false;
    while !stop.load(Ordering::SeqCst) {
        match Mapping::open(&mapping_name) {
            Ok(mapping) => {
                eprintln!("[pcm] connected {mapping_name}");
                waiting_logged = false;
                if !consume_mapping(&mapping, &tx, &stop) {
                    return;
                }
                eprintln!(
                    "[pcm] {mapping_name} 已失联；{} 秒后重新探测",
                    RETRY_DELAY.as_secs()
                );
            }
            Err(e) => {
                if !waiting_logged {
                    eprintln!(
                        "[pcm] 等待共享内存 {mapping_name}（{e}）；每 {} 秒探测一次",
                        RETRY_DELAY.as_secs()
                    );
                    waiting_logged = true;
                }
            }
        }
        if !wait_interruptible(&stop, RETRY_DELAY) {
            return;
        }
    }
}

#[cfg(not(windows))]
fn worker_loop(mapping_name: String, _tx: Sender<AudioChunk>, _stop: Arc<AtomicBool>) {
    eprintln!("[pcm] {mapping_name}: PCM 共享内存输入仅支持 Windows");
}

fn wait_interruptible(stop: &AtomicBool, duration: Duration) -> bool {
    let mut remaining = duration;
    let step = Duration::from_millis(100);
    while remaining > Duration::ZERO {
        if stop.load(Ordering::SeqCst) {
            return false;
        }
        let sleep = remaining.min(step);
        thread::sleep(sleep);
        remaining = remaining.saturating_sub(sleep);
    }
    !stop.load(Ordering::SeqCst)
}

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::ffi::c_void;
    use std::io;
    use std::ptr;
    use std::sync::atomic::AtomicU64;
    use std::time::Instant;

    const FILE_MAP_READ: u32 = 0x0004;
    const MAGIC: u32 = 0x4D43_5041;
    const ABI_VERSION: u32 = 1;
    const HEADER_BYTES: usize = 256;
    const SAMPLE_FORMAT_FLOAT32: u32 = 1;
    const BYTES_PER_SAMPLE: u32 = 4;
    const CAPACITY_FRAMES: usize = 524_288;
    const MAPPING_BYTES: usize = HEADER_BYTES + CAPACITY_FRAMES * 2 * 4;
    const MAX_CHUNK_FRAMES: u64 = 4096;
    const POLL_INTERVAL: Duration = Duration::from_millis(10);
    const STALE_AFTER: Duration = Duration::from_secs(5);

    type Handle = *mut c_void;

    extern "system" {
        fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
        fn MapViewOfFile(
            mapping: Handle,
            access: u32,
            offset_high: u32,
            offset_low: u32,
            bytes: usize,
        ) -> *mut c_void;
        fn UnmapViewOfFile(address: *const c_void) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    pub struct Mapping {
        handle: Handle,
        base: *const u8,
    }

    impl Mapping {
        pub fn open(name: &str) -> io::Result<Self> {
            let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                let handle = OpenFileMappingW(FILE_MAP_READ, 0, wide.as_ptr());
                if handle.is_null() {
                    return Err(io::Error::last_os_error());
                }
                // 请求完整的 ABI v1 最大区域；伪造或过小的同名映射会在这里失败。
                let view = MapViewOfFile(handle, FILE_MAP_READ, 0, 0, MAPPING_BYTES);
                if view.is_null() {
                    let error = io::Error::last_os_error();
                    CloseHandle(handle);
                    return Err(error);
                }
                Ok(Self {
                    handle,
                    base: view.cast(),
                })
            }
        }

        unsafe fn u32_at(&self, offset: usize) -> u32 {
            ptr::read_volatile(self.base.add(offset).cast::<u32>())
        }

        unsafe fn atomic_u64_at(&self, offset: usize) -> &AtomicU64 {
            &*self.base.add(offset).cast::<AtomicU64>()
        }

        fn sequence(&self) -> u64 {
            unsafe { self.atomic_u64_at(48).load(Ordering::Acquire) }
        }

        fn write_index(&self) -> u64 {
            unsafe { self.atomic_u64_at(40).load(Ordering::Acquire) }
        }

        fn read_once(&self, cursor: u64, previous: Option<Format>) -> ReadResult {
            let seq1 = self.sequence();
            if seq1 & 1 != 0 {
                return ReadResult::Retry;
            }

            let format = unsafe {
                if self.u32_at(0) != MAGIC
                    || self.u32_at(4) != ABI_VERSION
                    || self.u32_at(8) as usize != HEADER_BYTES
                    || self.u32_at(12) != SAMPLE_FORMAT_FLOAT32
                    || self.u32_at(24) != BYTES_PER_SAMPLE
                    || self.u32_at(28) as usize != CAPACITY_FRAMES
                {
                    return ReadResult::Invalid("ABI 头字段不匹配".into());
                }
                let sample_rate = self.u32_at(16);
                let channels = self.u32_at(20);
                if !(8000..=384_000).contains(&sample_rate) || !(1..=2).contains(&channels) {
                    return ReadResult::Invalid(format!(
                        "尚未得到有效音频格式 ({sample_rate}Hz, {channels}ch)"
                    ));
                }
                Format {
                    sample_rate,
                    channels,
                }
            };
            let end = self.write_index();

            if previous != Some(format) {
                return if self.sequence() == seq1 {
                    ReadResult::Reset { end, format }
                } else {
                    ReadResult::Retry
                };
            }
            if end <= cursor {
                return if self.sequence() == seq1 {
                    ReadResult::Idle { end }
                } else {
                    ReadResult::Retry
                };
            }

            let mut start = cursor;
            let mut discontinuity = false;
            if end - start > CAPACITY_FRAMES as u64 {
                start = end - CAPACITY_FRAMES as u64;
                discontinuity = true;
            }
            let next = (start + MAX_CHUNK_FRAMES).min(end);
            let data = unsafe { self.base.add(HEADER_BYTES).cast::<f32>() };
            let mut mono = Vec::with_capacity((next - start) as usize);
            for frame in start..next {
                let pos = (frame as usize) & (CAPACITY_FRAMES - 1);
                let sample = unsafe {
                    if format.channels == 1 {
                        ptr::read_volatile(data.add(pos))
                    } else {
                        let left = ptr::read_volatile(data.add(pos * 2));
                        let right = ptr::read_volatile(data.add(pos * 2 + 1));
                        (left + right) * 0.5
                    }
                };
                mono.push(sample);
            }

            if self.sequence() != seq1 {
                return ReadResult::Retry;
            }
            ReadResult::Chunk {
                samples: mono,
                sample_rate: format.sample_rate as i32,
                next,
                observed_write: end,
                discontinuity,
            }
        }
    }

    impl Drop for Mapping {
        fn drop(&mut self) {
            unsafe {
                UnmapViewOfFile(self.base.cast());
                CloseHandle(self.handle);
            }
        }
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    struct Format {
        sample_rate: u32,
        channels: u32,
    }

    enum ReadResult {
        Retry,
        Invalid(String),
        Reset {
            end: u64,
            format: Format,
        },
        Idle {
            end: u64,
        },
        Chunk {
            samples: Vec<f32>,
            sample_rate: i32,
            next: u64,
            observed_write: u64,
            discontinuity: bool,
        },
    }

    /// 返回 false 表示接收端已关闭；true 表示映射失联，需要外层重连。
    pub fn consume_mapping(mapping: &Mapping, tx: &Sender<AudioChunk>, stop: &AtomicBool) -> bool {
        let mut cursor = 0;
        let mut format = None;
        let mut discontinuity = true;
        let mut last_write = 0;
        let mut last_progress = Instant::now();
        let mut caught_up = last_progress;

        while !stop.load(Ordering::SeqCst) {
            let before_read = Instant::now();
            match mapping.read_once(cursor, format) {
                ReadResult::Retry => thread::yield_now(),
                ReadResult::Invalid(reason) => {
                    eprintln!("[pcm] 无效或未就绪的共享内存: {reason}");
                    return true;
                }
                ReadResult::Reset { end, format: new } => {
                    caught_up = before_read;
                    cursor = end;
                    format = Some(new);
                    discontinuity = true;
                    last_write = end;
                    last_progress = Instant::now();
                    eprintln!(
                        "[pcm] format {}Hz {}ch；从最新写入位置开始",
                        new.sample_rate, new.channels
                    );
                }
                ReadResult::Idle { end } => {
                    caught_up = before_read;
                    if end != last_write {
                        last_write = end;
                        last_progress = Instant::now();
                    } else if last_progress.elapsed() >= STALE_AFTER {
                        return true;
                    }
                    thread::sleep(POLL_INTERVAL);
                }
                ReadResult::Chunk {
                    samples,
                    sample_rate,
                    next,
                    observed_write,
                    discontinuity: overwritten,
                } => {
                    cursor = next;
                    if observed_write != last_write {
                        last_write = observed_write;
                        last_progress = Instant::now();
                    }
                    let chunk = AudioChunk {
                        samples,
                        sample_rate,
                        discontinuity: discontinuity || overwritten,
                        // The writer provides a cursor, not a clock. Use the last empty read.
                        captured_at: Some(caught_up),
                    };
                    if next == observed_write {
                        caught_up = before_read;
                    }
                    discontinuity = false;
                    if tx.send(chunk).is_err() {
                        return false;
                    }
                }
            }
        }
        false
    }

    unsafe impl Send for Mapping {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_protocol_names() {
        assert_eq!(normalize_name("MIC").unwrap(), "Local\\AudioCorePCM_MIC");
        assert_eq!(
            normalize_name("Local\\AudioCorePCM_MIC").unwrap(),
            "Local\\AudioCorePCM_MIC"
        );
        assert!(normalize_name("bad-name").is_err());
    }
}
