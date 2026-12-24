//! C interface of [simcore_live::Port] for programs in other languages, built as `simcore_ffi.dll`,
//! `libsimcore_ffi.so` or `libsimcore_ffi.dylib`.
//!
//! Create a handle per followed match with [simcore_create], send each JSON request with [simcore_request] and
//! release every reply with [simcore_free]. [simcore_request_view] lends the reply instead. Use a handle from one
//! thread at a time. Every reply is `{"ok":true,"data":…}` or `{"ok":false,"error":…}`.
use serde_json::{Value, json};
use simcore_live::Port;
use std::{
    ffi::{CStr, CString, c_char},
    panic::{AssertUnwindSafe, catch_unwind},
    ptr,
};

// Battles run about a tenth faster than on the system allocator. A program that links this crate and brings its own
// allocator turns the default features off. On macOS mimalloc uses fixed TLS slots, which two such libraries in one
// process would share.
#[cfg(all(feature = "mimalloc", not(target_os = "macos")))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// One followed match and the reply last lent by [simcore_request_view].
#[derive(Default)]
pub struct Handle {
    port: Port,
    reply: Vec<u8>,
}

/// The version of these functions and of the JSON requests behind them.
#[unsafe(no_mangle)]
pub extern "C" fn simcore_abi_version() -> u32 {
    5
}

#[unsafe(no_mangle)]
pub extern "C" fn simcore_create() -> *mut Handle {
    Box::into_raw(Box::new(Handle::default()))
}

/// Returns an owned UTF-8 JSON string. Release it once with [simcore_free].
///
/// # Safety
/// A non-null handle must be a live, exclusively accessed [simcore_create] result.
/// A non-null request must point to a readable NUL-terminated string for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn simcore_request(
    handle: *mut Handle,
    request: *const c_char,
) -> *mut c_char {
    let response = unsafe { reply(handle, request) };
    serde_json::to_vec(&response)
        .ok()
        .and_then(|b| CString::new(b).ok())
        .map_or(ptr::null_mut(), CString::into_raw)
}

/// Returns a borrowed UTF-8 JSON slice of `len` bytes without a closing NUL, valid until the next request or
/// [simcore_destroy]. Never pass it to [simcore_free].
///
/// # Safety
/// Same handle and request requirements as [simcore_request]. `len` must be writable, aligned and disjoint from
/// handle and request.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn simcore_request_view(
    handle: *mut Handle,
    request: *const c_char,
    len: *mut usize,
) -> *const u8 {
    if len.is_null() || !len.is_aligned() || handle.is_null() || !handle.is_aligned() {
        return ptr::null();
    }
    let response = unsafe { reply(handle, request) };
    let Ok(reply) = serde_json::to_vec(&response) else {
        return ptr::null();
    };
    let buf = unsafe { &mut (*handle).reply };
    *buf = reply;
    unsafe { *len = buf.len() };
    buf.as_ptr()
}

unsafe fn reply(handle: *mut Handle, request: *const c_char) -> Value {
    if handle.is_null() || !handle.is_aligned() || request.is_null() {
        return json!({"ok":false,"error":"invalid handle or request pointer"});
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: see the caller requirements above. No pointer escapes this call.
        let text = unsafe { CStr::from_ptr(request) }.to_bytes();
        unsafe { &mut *handle }.port.reply(text)
    }))
    .unwrap_or_else(
        |_| json!({"ok":false,"error":"internal error, destroy this handle and start a new one"}),
    )
}

/// # Safety
/// Pass null or an unmodified [simcore_request] result, exactly once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn simcore_free(response: *mut c_char) {
    if !response.is_null() {
        drop(unsafe { CString::from_raw(response) });
    }
}

/// # Safety
/// Pass null or a live [simcore_create] result, exactly once, after all requests.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn simcore_destroy(handle: *mut Handle) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}

#[cfg(test)]
mod tests;
