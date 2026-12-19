mod shared_pcm;

use nowsub_module_api::{Bytes, Handle, InputApi, InputStream, ABI};
use std::{mem::size_of, ptr, sync::mpsc::channel};

unsafe extern "C" fn open(config: Bytes) -> Handle {
    let Ok(mapping) = config.text() else {
        return ptr::null_mut();
    };
    let (tx, rx) = channel();
    match shared_pcm::open(mapping, tx) {
        Ok(reader) => InputStream::into_handle(mapping.into(), rx, reader),
        Err(_) => ptr::null_mut(),
    }
}

static API: InputApi = InputApi {
    size: size_of::<InputApi>(),
    abi: ABI,
    list: None,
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
