use crate::{cli::Args, modules};
use anyhow::{ensure, Result};
use libloading::Library;
use nowsub_module_api::{AudioChunk, Block, Bytes, Handle, InputApi, InputWatchApi, ABI};
use std::{
    mem::{size_of, MaybeUninit},
    slice,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::RecvTimeoutError,
    },
    time::{Duration, Instant},
};

pub struct InputModule {
    _library: Library,
    api: *const InputApi,
    block_age: Option<unsafe extern "C" fn(Handle) -> u64>,
}

pub struct AudioStream<'a> {
    module: &'a InputModule,
    raw: Handle,
    empty_at: Option<Instant>,
    live_at: Option<Instant>,
    pub name: String,
    pub selector: String,
}

pub struct InputWatch<'a> {
    _module: &'a InputModule,
    api: &'a InputWatchApi,
    raw: Handle,
    changed: Box<AtomicBool>,
}

impl InputWatch<'_> {
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }
}

impl Drop for InputWatch<'_> {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.raw) }
    }
}

impl InputModule {
    pub fn load(args: &Args) -> Result<Self> {
        let name = args
            .input
            .as_deref()
            .unwrap_or(if args.pcm_shared.is_some() {
                "pcm"
            } else {
                "device"
            });
        Self::load_named(args, name)
    }

    pub fn load_named(args: &Args, name: &str) -> Result<Self> {
        let (_library, api) = unsafe { modules::load(args, name, "in", b"nowsub_input_v1\0") }?;
        let block_age = unsafe {
            _library
                .get::<unsafe extern "C" fn(Handle) -> u64>(b"nowsub_input_block_age_ns_v1\0")
                .ok()
                .map(|symbol| *symbol)
        };
        Ok(Self {
            _library,
            api,
            block_age,
        })
    }

    pub fn watch(&self) -> Option<InputWatch<'_>> {
        unsafe extern "C" fn notify(context: Handle) {
            (&*context.cast::<AtomicBool>()).store(true, Ordering::Release);
        }
        unsafe {
            let entry = self
                ._library
                .get::<unsafe extern "C" fn() -> *const InputWatchApi>(b"nowsub_input_watch_v1\0")
                .ok()?;
            let api = entry().as_ref()?;
            if api.size < size_of::<InputWatchApi>() || api.abi != ABI {
                return None;
            }
            let mut changed = Box::new(AtomicBool::new(false));
            let raw = (api.open)(notify, (&mut *changed as *mut AtomicBool).cast());
            if raw.is_null() {
                return None;
            }
            Some(InputWatch {
                _module: self,
                api,
                raw,
                changed,
            })
        }
    }

    pub fn selectable(&self) -> bool {
        unsafe { (*self.api).list.is_some() }
    }

    pub fn list(&self) -> Result<Vec<(String, String)>> {
        unsafe extern "C" fn add(context: Handle, id: Bytes, name: Bytes) {
            if [id, name]
                .iter()
                .any(|part| part.len > 4096 || part.data.is_null())
            {
                return;
            }
            if let (Ok(id), Ok(name)) = (id.text(), name.text()) {
                (*context.cast::<Vec<(String, String)>>()).push((id.into(), name.into()));
            }
        }
        let mut devices: Vec<(String, String)> = Vec::new();
        if let Some(list) = unsafe { (*self.api).list } {
            ensure!(
                unsafe { list(add, (&mut devices as *mut Vec<_>).cast()) } > 0,
                "无法枚举输入设备"
            );
        }
        Ok(devices)
    }

    pub fn open(&self, selector: &str) -> Result<AudioStream<'_>> {
        let raw = unsafe { ((*self.api).open)(Bytes::borrowed(selector.as_bytes())) };
        ensure!(!raw.is_null(), "无法打开指定音频输入");
        let mut name = Vec::new();
        unsafe {
            ((*self.api).name)(raw, modules::collect, (&mut name as *mut Vec<u8>).cast());
        }
        Ok(AudioStream {
            module: self,
            raw,
            empty_at: None,
            live_at: None,
            name: String::from_utf8_lossy(&name).into_owned(),
            selector: selector.into(),
        })
    }
}

impl AudioStream<'_> {
    pub fn recv_timeout(
        &mut self,
        timeout: Duration,
        learning: Option<Instant>,
    ) -> Result<AudioChunk, RecvTimeoutError> {
        // Older modules lack capture times. Process backlog normally until a read finds it empty.
        let timeout = if self.module.block_age.is_none() && learning > self.empty_at {
            Duration::ZERO
        } else {
            timeout
        };
        let mut block = MaybeUninit::<Block>::uninit();
        match unsafe {
            ((*self.module.api).read)(self.raw, timeout.as_millis() as u32, block.as_mut_ptr())
        } {
            0 => {
                self.empty_at = Some(Instant::now());
                Err(RecvTimeoutError::Timeout)
            }
            1 => {
                let block = unsafe { block.assume_init() };
                if block.samples.is_null()
                    || block.frames == 0
                    || block.frames > 524288
                    || !(8000..=384000).contains(&block.sample_rate)
                {
                    return Err(RecvTimeoutError::Disconnected);
                }
                let captured_at = match self.module.block_age {
                    Some(age) if learning.is_some() => {
                        let now = Instant::now();
                        let nanos = unsafe { age(self.raw) };
                        now.checked_sub(Duration::from_nanos(nanos))
                    }
                    // A callback may already have been recording when the queue was empty.
                    None => std::mem::replace(&mut self.live_at, self.empty_at),
                    Some(_) => None,
                };
                let samples =
                    unsafe { slice::from_raw_parts(block.samples, block.frames) }.to_vec();
                Ok(AudioChunk {
                    samples,
                    sample_rate: block.sample_rate,
                    discontinuity: block.discontinuity != 0,
                    captured_at,
                })
            }
            _ => Err(RecvTimeoutError::Disconnected),
        }
    }
}

impl Drop for AudioStream<'_> {
    fn drop(&mut self) {
        unsafe { ((*self.module.api).close)(self.raw) }
    }
}
