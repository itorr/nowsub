mod audio;

use nowsub_module_api::{Bytes, Device, Handle, InputApi, InputStream, ABI};
use std::{mem::size_of, ptr};

unsafe extern "C" fn list(emit: Device, context: Handle) -> i32 {
    match audio::devices() {
        Ok(devices) => {
            for (id, name) in devices {
                emit(
                    context,
                    Bytes::borrowed(id.as_bytes()),
                    Bytes::borrowed(name.as_bytes()),
                );
            }
            1
        }
        Err(_) => -1,
    }
}

unsafe extern "C" fn open(config: Bytes) -> Handle {
    let Ok(config) = config.text() else {
        return ptr::null_mut();
    };
    let stream = if let Some(substr) = config.strip_prefix("match:") {
        audio::open(substr)
    } else {
        audio::open_exact(config)
    };
    match stream {
        Ok(stream) => InputStream::into_handle(stream.name, stream.rx, stream.guard),
        Err(error) => {
            eprintln!("[audio] failed to open capture stream: {error:#}");
            ptr::null_mut()
        }
    }
}

static API: InputApi = InputApi {
    size: size_of::<InputApi>(),
    abi: ABI,
    list: Some(list),
    open,
    close: InputStream::close,
    name: InputStream::name,
    read: InputStream::read,
};

#[no_mangle]
pub extern "C" fn nowsub_input_v1() -> *const InputApi {
    &API
}

/// # Safety
/// `stream` must be a live handle returned by this module.
#[no_mangle]
pub unsafe extern "C" fn nowsub_input_block_age_ns_v1(stream: Handle) -> u64 {
    InputStream::block_age_ns(stream)
}
