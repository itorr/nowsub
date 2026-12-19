use std::{
    ffi::c_void,
    ptr, slice, str,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

pub const ABI: u32 = 1;
pub type Handle = *mut c_void;
pub type Emit = unsafe extern "C" fn(Handle, Bytes);
pub type Device = unsafe extern "C" fn(Handle, Bytes, Bytes);
pub type Open = unsafe extern "C" fn(Bytes) -> Handle;
pub type Close = unsafe extern "C" fn(Handle);
pub type Changed = unsafe extern "C" fn(Handle);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    pub data: *const u8,
    pub len: usize,
}

impl Bytes {
    pub fn borrowed(data: &[u8]) -> Self {
        Self {
            data: data.as_ptr(),
            len: data.len(),
        }
    }

    /// # Safety
    /// 调用方负责保证数据在本次 ABI 调用期间有效。
    pub unsafe fn as_slice<'a>(self) -> &'a [u8] {
        if self.len == 0 {
            &[]
        } else {
            slice::from_raw_parts(self.data, self.len)
        }
    }

    /// # Safety
    /// 与 `as_slice` 相同，另外检查 UTF-8。
    pub unsafe fn text<'a>(self) -> Result<&'a str, str::Utf8Error> {
        str::from_utf8(self.as_slice())
    }
}

#[repr(C)]
pub struct InputApi {
    pub size: usize,
    pub abi: u32,
    pub list: Option<unsafe extern "C" fn(Device, Handle) -> i32>,
    pub open: Open,
    pub close: Close,
    pub name: unsafe extern "C" fn(Handle, Emit, Handle),
    pub read: unsafe extern "C" fn(Handle, u32, *mut Block) -> i32,
}

/// 可选发现接口，由 nowsub_input_watch_v1 返回，关闭时等待最后一个回调结束。
#[repr(C)]
pub struct InputWatchApi {
    pub size: usize,
    pub abi: u32,
    pub open: unsafe extern "C" fn(Changed, Handle) -> Handle,
    pub close: Close,
}

#[repr(C)]
pub struct AsrApi {
    pub size: usize,
    pub abi: u32,
    pub open: Open,
    pub close: Close,
    pub decode: unsafe extern "C" fn(Handle, *const f32, usize, u32, Emit, Handle) -> i32,
}

#[repr(C)]
pub struct TranslationApi {
    pub size: usize,
    pub abi: u32,
    pub open: Open,
    pub close: Close,
    pub translate: unsafe extern "C" fn(Handle, Bytes, Emit, Handle) -> i32,
}

#[repr(C)]
pub struct Block {
    pub samples: *const f32,
    pub frames: usize,
    pub sample_rate: i32,
    pub discontinuity: u32,
}

pub struct AudioChunk {
    pub samples: Vec<f32>,
    pub sample_rate: i32,
    pub discontinuity: bool,
    pub captured_at: Option<Instant>,
}

/// 输入模块可用的工作线程接收端。借出的样本在下一次读取前有效。
pub struct InputStream {
    name: String,
    rx: Receiver<AudioChunk>,
    last: Option<AudioChunk>,
    _owner: Box<dyn std::any::Any>,
}

impl InputStream {
    pub fn into_handle(
        name: String,
        rx: Receiver<AudioChunk>,
        owner: impl std::any::Any,
    ) -> Handle {
        Box::into_raw(Box::new(Self {
            name,
            rx,
            last: None,
            _owner: Box::new(owner),
        }))
        .cast()
    }

    /// # Safety
    /// `stream` 必须是此模块尚未关闭的句柄。
    pub unsafe extern "C" fn close(stream: Handle) {
        drop(Box::from_raw(stream.cast::<Self>()));
    }

    /// # Safety
    /// 句柄和回调必须在本次调用期间有效。
    pub unsafe extern "C" fn name(stream: Handle, emit: Emit, context: Handle) {
        emit(
            context,
            Bytes::borrowed((*stream.cast::<Self>()).name.as_bytes()),
        );
    }

    /// # Safety
    /// Called serially on a live input stream, after a successful read.
    pub unsafe fn block_age_ns(stream: Handle) -> u64 {
        (*stream.cast::<Self>())
            .last
            .as_ref()
            .and_then(|block| block.captured_at)
            .map_or(u64::MAX, |start| start.elapsed().as_nanos() as u64)
    }

    /// # Safety
    /// 每个句柄串行读取，`output` 指向可写内存。
    pub unsafe extern "C" fn read(stream: Handle, timeout_ms: u32, output: *mut Block) -> i32 {
        let stream = &mut *stream.cast::<Self>();
        let chunk = match stream
            .rx
            .recv_timeout(Duration::from_millis(timeout_ms.into()))
        {
            Ok(chunk) => chunk,
            Err(RecvTimeoutError::Timeout) => return 0,
            Err(RecvTimeoutError::Disconnected) => return -1,
        };
        let block = Block {
            samples: chunk.samples.as_ptr(),
            frames: chunk.samples.len(),
            sample_rate: chunk.sample_rate,
            discontinuity: chunk.discontinuity.into(),
        };
        stream.last = Some(chunk);
        ptr::write(output, block);
        1
    }
}
