//! Exports through which the host page answers calls.

use nativeview_abi::{NvModStatus, direct_opt_bytes_arg, direct_str_arg, direct_wire_arg};

use super::{INFLIGHT, INFLIGHT_PAUSE, INFLIGHT_WRITE, LAST_TRANSFERS, RESUME_URL};

/// Completes an in-flight WASM `nv_http_fetch` request (`status == 0` + wire `HttpResponse` or `< 0`).
/// # Safety
/// When `resp_len > 0`, `resp_ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_complete(
    request_id: u64,
    status: i32,
    resp_ptr: *const u8,
    resp_len: usize,
) {
    let Some(done) = INFLIGHT.with(|slot| slot.borrow_mut().remove(&request_id)) else {
        return;
    };
    if status < 0 {
        return done(Err(NvModStatus::from_i32(status)));
    }
    // SAFETY: The host keeps the response frame immutable until this callback returns.
    let response = unsafe { direct_wire_arg(resp_ptr, resp_len) };
    done(response.map_err(|_| NvModStatus::Codec));
}

/// Completes an in-flight `write_stream_chunk` call.
#[unsafe(no_mangle)]
pub extern "C" fn nv_http_wasm_write_chunk_done(request_id: u64, status: i32) {
    if let Some(done) = INFLIGHT_WRITE.with(|slot| slot.borrow_mut().remove(&request_id)) {
        done(if status < 0 {
            Err(NvModStatus::from_i32(status))
        } else {
            Ok(())
        });
    }
}

/// Completes an in-flight `pause_transfer` call with an optional opaque resume token.
/// # Safety
/// When `token_len > 0`, `token_ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_pause_complete(
    request_id: u64,
    status: i32,
    has_token: u32,
    token_ptr: *const u8,
    token_len: usize,
) {
    let Some(done) = INFLIGHT_PAUSE.with(|slot| slot.borrow_mut().remove(&request_id)) else {
        return;
    };
    if status < 0 {
        return done(Err(NvModStatus::from_i32(status)));
    }
    let Ok(present) = u8::try_from(has_token) else {
        return done(Err(NvModStatus::Codec));
    };
    // SAFETY: The borrowed token stays valid until the host releases the callback frame.
    let token = unsafe { direct_opt_bytes_arg(present, token_ptr, token_len) };
    done(token.map_err(|_| NvModStatus::Codec));
}

/// Supplies the URL of a resume token during synchronous `resume_url`.
/// # Safety
/// When `len > 0`, `ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_set_resume_url(ptr: *const u8, len: usize) -> i32 {
    // SAFETY: The host lends the UTF-8 bytes for the duration of this synchronous call.
    let Ok(url) = (unsafe { direct_str_arg(ptr, len) }) else {
        return NvModStatus::Codec.as_i32();
    };
    RESUME_URL.with(|slot| *slot.borrow_mut() = url.to_owned());
    NvModStatus::Ok.as_i32()
}

/// Supplies wire-encoded `Vec<TransferInfo>` during synchronous `list_transfers`.
/// # Safety
/// When `len > 0`, `ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_set_transfer_list(ptr: *const u8, len: usize) -> i32 {
    // SAFETY: The host lends the encoded list until this synchronous decode returns.
    let parsed = unsafe { direct_wire_arg(ptr, len) }.map_err(|_| NvModStatus::Codec);
    let ok = parsed.is_ok();
    LAST_TRANSFERS.with(|slot| *slot.borrow_mut() = Some(parsed));
    if ok {
        NvModStatus::Ok.as_i32()
    } else {
        NvModStatus::Codec.as_i32()
    }
}
