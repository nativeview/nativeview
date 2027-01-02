//! Minimal `wasm32` host-`fetch` bridge for [`super::DirectQueryEngine`], mirroring
//! `nativeview-http`'s `nv_http_fetch` import so browser and Node WASM guests run real async
//! `fetch` and `run_action` RPC calls with `AbortController` cancellation and server tag
//! invalidation without bundling native socket/TLS dependencies.

#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::collections::HashMap;

use nativeview_abi::NvModStatus;
use nativeview_codec::{ByteReader, ByteWriter, CodecError};

/// Decoded HTTP response returned by the JS `nv_query_fetch` host import.
pub(super) struct WasmHttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

type DoneCb = Box<dyn FnOnce(Result<WasmHttpResponse, NvModStatus>)>;

thread_local! {
    static INFLIGHT: RefCell<HashMap<u64, DoneCb>> = RefCell::new(HashMap::new());
}

#[link(wasm_import_module = "nv_query_fetch")]
unsafe extern "C" {
    fn start_fetch(request_id: u64, req_ptr: *const u8, req_len: usize) -> i32;
    fn cancel_fetch(request_id: u64);
}

pub(super) fn build_rpc_url(base_url: &str, rpc_prefix: &str, proc_name: &str) -> String {
    let base = base_url.trim_end_matches('/');
    let prefix = if rpc_prefix.is_empty() {
        "/rpc"
    } else {
        rpc_prefix
    };
    let prefix_trimmed = prefix.trim_matches('/');
    let proc_trimmed = proc_name.trim_start_matches('/');
    if prefix_trimmed.is_empty() {
        format!("{base}/{proc_trimmed}")
    } else {
        format!("{base}/{prefix_trimmed}/{proc_trimmed}")
    }
}

fn encode_request(url: &str, bearer_token: Option<&str>, body: &[u8], timeout_ms: u32) -> Result<ByteWriter, CodecError> {
    let mut w = ByteWriter::new();
    w.write_str(url)?;
    w.write_bool(bearer_token.is_some());
    if let Some(token) = bearer_token {
        w.write_str(token)?;
    }
    w.write_bytes(body)?;
    w.write_u32(timeout_ms);
    Ok(w)
}

pub(super) fn start_rpc(
    request_id: u64,
    url: &str,
    bearer_token: Option<&str>,
    body: &[u8],
    timeout_ms: u32,
    on_done: impl FnOnce(Result<WasmHttpResponse, NvModStatus>) + 'static,
) {
    let Ok(request) = encode_request(url, bearer_token.filter(|token| !token.is_empty()), body, timeout_ms) else {
        on_done(Err(NvModStatus::Codec));
        return;
    };

    INFLIGHT.with(|slot| {
        slot.borrow_mut().insert(request_id, Box::new(on_done));
    });
    let bytes = request.as_slice();
    let ptr = if bytes.is_empty() {
        core::ptr::null()
    } else {
        bytes.as_ptr()
    };
    // SAFETY: Imported JS `nv_query_fetch.start_fetch` synchronously copies `ptr..bytes.len()`.
    let rc = unsafe { start_fetch(request_id, ptr, bytes.len()) };
    if rc != NvModStatus::Ok.as_i32()
        && let Some(cb) = INFLIGHT.with(|slot| slot.borrow_mut().remove(&request_id))
    {
        cb(Err(NvModStatus::from_i32(rc)));
    }
}

pub(super) fn cancel_rpc(request_id: u64) {
    // SAFETY: Imported JS `nv_query_fetch.cancel_fetch` aborts any in-flight `AbortController`.
    nativeview_abi::cancel_local_inflight(&INFLIGHT, request_id, |id| unsafe { cancel_fetch(id) });
}

/// Completes an in-flight WASM `nv_query_fetch` RPC call with either `status == 0` and a wire
/// response `(u16 status, u32 header_count, (str, str)*, bytes body)` or a negative `NvModStatus`.
///
/// # Safety
/// When `resp_len > 0`, `resp_ptr` must point to valid WASM linear-memory bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_query_wasm_complete(
    request_id: u64,
    status: i32,
    resp_ptr: *const u8,
    resp_len: usize,
) {
    let Some(done) = INFLIGHT.with(|slot| slot.borrow_mut().remove(&request_id)) else {
        return;
    };
    if status < 0 {
        done(Err(NvModStatus::from_i32(status)));
        return;
    }
    let bytes = if resp_len == 0 || resp_ptr.is_null() {
        &[]
    } else {
        // SAFETY: Caller allocated `resp_ptr..resp_len` inside WASM linear memory.
        unsafe { core::slice::from_raw_parts(resp_ptr, resp_len) }
    };
    let mut r = ByteReader::new(bytes);
    let Ok(http_status) = r.read_u16() else {
        done(Err(NvModStatus::Codec));
        return;
    };
    let Ok(hdr_count) = r.read_u32() else {
        done(Err(NvModStatus::Codec));
        return;
    };
    let mut headers = Vec::with_capacity((hdr_count as usize).min(256));
    for _ in 0..hdr_count {
        let Ok(k) = r.read_str(4 * 1024) else {
            done(Err(NvModStatus::Codec));
            return;
        };
        let Ok(v) = r.read_str(16 * 1024) else {
            done(Err(NvModStatus::Codec));
            return;
        };
        headers.push((k.to_owned(), v.to_owned()));
    }
    let Ok(body) = r.read_bytes(16 * 1024 * 1024) else {
        done(Err(NvModStatus::Codec));
        return;
    };
    done(Ok(WasmHttpResponse {
        status: http_status,
        headers,
        body: body.to_vec(),
    }));
}
