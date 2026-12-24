//! Exports through which the host page answers calls and reports events.

use nativeview_abi::NvModStatus;
use nativeview_abi::codec::{ByteReader, NvDecode};

use crate::spec::{
    HttpResponse, HttpResponseHead, HttpTransactionMetrics, TransferInfo, TransferProgress,
    TransferStateEvent, push_http_response_head, push_http_stream_chunk, push_http_stream_closed,
    push_http_transfer_progress, push_http_transfer_state,
};

use super::{INFLIGHT, INFLIGHT_PAUSE, INFLIGHT_WRITE, LAST_TRANSFERS, RESUME_URL};

unsafe fn raw_slice<'a>(ptr: *const u8, len: usize) -> &'a [u8] {
    if len == 0 || ptr.is_null() {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(ptr, len) }
    }
}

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
    done(
        HttpResponse::decode_exact(unsafe { raw_slice(resp_ptr, resp_len) })
            .map_err(|_| NvModStatus::Codec),
    );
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
    done(Ok((has_token != 0).then(|| {
        unsafe { raw_slice(token_ptr, token_len) }.to_vec()
    })));
}

/// Emits `response_head` for `stream_id` from wire-encoded `HttpResponseHead`.
/// # Safety
/// When `head_len > 0`, `head_ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_emit_response_head(
    stream_id: u64,
    head_ptr: *const u8,
    head_len: usize,
) -> i32 {
    match HttpResponseHead::decode_exact(unsafe { raw_slice(head_ptr, head_len) }) {
        Ok(head) => push_http_response_head(stream_id, head).as_i32(),
        Err(_) => NvModStatus::Codec.as_i32(),
    }
}

/// Emits `stream_chunk` for `stream_id` directly from linear memory.
/// # Safety
/// When `chunk_len > 0`, `chunk_ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_emit_stream_chunk(
    stream_id: u64,
    chunk_ptr: *const u8,
    chunk_len: usize,
    eof: u32,
) -> i32 {
    push_http_stream_chunk(
        stream_id,
        unsafe { raw_slice(chunk_ptr, chunk_len) },
        eof != 0,
    )
    .as_i32()
}

/// Emits `stream_closed` for `stream_id` with optional wire-encoded `HttpTransactionMetrics`.
/// # Safety
/// When `metrics_len > 0`, `metrics_ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_emit_stream_closed(
    stream_id: u64,
    status: i32,
    has_metrics: u32,
    metrics_ptr: *const u8,
    metrics_len: usize,
) -> i32 {
    let metrics = if has_metrics == 0 {
        None
    } else {
        match HttpTransactionMetrics::decode_exact(unsafe { raw_slice(metrics_ptr, metrics_len) }) {
            Ok(m) => Some(m),
            Err(_) => return NvModStatus::Codec.as_i32(),
        }
    };
    push_http_stream_closed(stream_id, NvModStatus::from_i32(status), metrics).as_i32()
}

/// Emits `transfer_progress` from wire-encoded `TransferProgress`.
/// # Safety
/// When `len > 0`, `ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_emit_transfer_progress(ptr: *const u8, len: usize) -> i32 {
    match TransferProgress::decode_exact(unsafe { raw_slice(ptr, len) }) {
        Ok(p) => push_http_transfer_progress(p).as_i32(),
        Err(_) => NvModStatus::Codec.as_i32(),
    }
}

/// Emits `transfer_state` from wire-encoded `TransferStateEvent`.
/// # Safety
/// When `len > 0`, `ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_emit_transfer_state(ptr: *const u8, len: usize) -> i32 {
    match TransferStateEvent::decode_exact(unsafe { raw_slice(ptr, len) }) {
        Ok(ev) => push_http_transfer_state(ev).as_i32(),
        Err(_) => NvModStatus::Codec.as_i32(),
    }
}

/// Supplies the URL of a resume token during synchronous `resume_url`.
/// # Safety
/// When `len > 0`, `ptr` must point to valid linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_http_wasm_set_resume_url(ptr: *const u8, len: usize) -> i32 {
    // SAFETY: Guaranteed by the caller.
    let Ok(url) = std::str::from_utf8(unsafe { raw_slice(ptr, len) }) else {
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
    let mut r = ByteReader::new(unsafe { raw_slice(ptr, len) });
    let parsed = Vec::<TransferInfo>::decode(&mut r)
        .and_then(|v| {
            r.finish()?;
            Ok(v)
        })
        .map_err(|_| NvModStatus::Codec);
    let ok = parsed.is_ok();
    LAST_TRANSFERS.with(|slot| *slot.borrow_mut() = Some(parsed));
    if ok {
        NvModStatus::Ok.as_i32()
    } else {
        NvModStatus::Codec.as_i32()
    }
}
