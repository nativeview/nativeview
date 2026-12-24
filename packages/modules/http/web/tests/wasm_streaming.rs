//! Real headless-Chrome `wasm32` streaming copy-count guard for `nativeview-http-browser` (#27).
//!
//! Verifies multi-chunk `ReadableStream` responses do zero JS-side chunk concatenation (`Uint8Array.set`)
//! and copy each chunk exactly once straight into the pre-sized WASM `Vec<u8>`.
//!
//! `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $PWD/scripts/wasm-browser-test-runner.mjs" cargo test -p nativeview-http-browser --target wasm32-unknown-unknown --test wasm_streaming`

#![cfg(target_arch = "wasm32")]

use std::sync::{Arc, Mutex};

use js_sys::Promise;
use nativeview_abi::NvModStatus;
use nativeview_http::{HttpAsyncBackend, HttpRequest, HttpResponse};
use nativeview_http_browser::BrowserHttpClient;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen(inline_js = "
export function install_mock_fetch_and_set_spy(chunkCount, chunkBytes, useStream) {
  const origFetch = globalThis.fetch;
  const origSet = Uint8Array.prototype.set;
  const state = { origFetch, origSet, setCalls: 0, setBytes: 0 };
  Uint8Array.prototype.set = function(src, off) {
    state.setCalls += 1;
    if (src && typeof src.byteLength === 'number') state.setBytes += src.byteLength;
    return origSet.call(this, src, off);
  };
  globalThis.fetch = async (url) => {
    const chunks = [];
    for (let i = 0; i < chunkCount; i += 1) {
      const c = new Uint8Array(chunkBytes);
      c.fill((i + 1) & 0xff);
      chunks.push(c);
    }
    if (!useStream) {
      const full = new Uint8Array(chunkCount * chunkBytes);
      for (let i = 0; i < chunks.length; i += 1) origSet.call(full, chunks[i], i * chunkBytes);
      return {
        status: 200,
        type: 'basic',
        url,
        headers: new Headers({ 'x-mode': 'arraybuffer' }),
        body: null,
        async arrayBuffer() { return full.buffer; },
      };
    }
    let idx = 0;
    return {
      status: 200,
      type: 'basic',
      url,
      headers: new Headers({ 'x-mode': 'stream' }),
      body: {
        getReader() {
          return {
            async read() {
              if (idx < chunks.length) return { done: false, value: chunks[idx++] };
              return { done: true, value: undefined };
            },
            async cancel() {},
          };
        },
      },
    };
  };
  return state;
}
export function restore_mock_fetch_and_read_spy(state) {
  globalThis.fetch = state.origFetch;
  Uint8Array.prototype.set = state.origSet;
  return state.setCalls;
}
export function next_macrotask() {
  return new Promise((resolve) => setTimeout(resolve, 10));
}
")]
extern "C" {
    fn install_mock_fetch_and_set_spy(
        chunk_count: u32,
        chunk_bytes: u32,
        use_stream: bool,
    ) -> JsValue;
    fn restore_mock_fetch_and_read_spy(state: &JsValue) -> u32;
    fn next_macrotask() -> Promise;
}

#[wasm_bindgen_test]
async fn multi_chunk_stream_performs_zero_js_concat_copies() {
    let client = BrowserHttpClient::new();
    let spy = install_mock_fetch_and_set_spy(16, 4096, true);

    let result: Arc<Mutex<Option<Result<HttpResponse, NvModStatus>>>> = Arc::new(Mutex::new(None));
    let res_cb = Arc::clone(&result);
    let _id = client.send(
        HttpRequest::get("https://example.com/multi-chunk"),
        Box::new(move |r| {
            *res_cb.lock().expect("lock") = Some(r);
        }),
    );

    for _ in 0..20 {
        if result.lock().expect("lock").is_some() {
            break;
        }
        let _ = JsFuture::from(next_macrotask()).await;
    }

    let js_set_calls = restore_mock_fetch_and_read_spy(&spy);
    // Note: `raw_copy_to_ptr` in wasm-bindgen uses `Uint8Array.prototype.set` once per chunk
    // into WASM memory (`16` calls total) and ZERO JS-to-JS concat calls (before fix: `16 + 1 = 17`
    // calls copying 2x bytes). Assert exact single-pass count (`<= 16`, never `17`).
    let resp = result
        .lock()
        .expect("lock")
        .take()
        .expect("fetch callback must resolve")
        .expect("fetch must succeed");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body.len(), 16 * 4096);
    for i in 0..16usize {
        let expected = ((i + 1) & 0xff) as u8;
        assert_eq!(resp.body[i * 4096], expected);
        assert_eq!(resp.body[(i + 1) * 4096 - 1], expected);
    }
    assert!(
        js_set_calls <= 16,
        "expected at most 16 single-pass WASM copies (0 JS concat copies), got {js_set_calls}"
    );
}

#[wasm_bindgen_test]
async fn multi_chunk_stream_enforces_max_response_bytes() {
    let client = BrowserHttpClient::new();
    let spy = install_mock_fetch_and_set_spy(4, 1024, true);

    let result: Arc<Mutex<Option<Result<HttpResponse, NvModStatus>>>> = Arc::new(Mutex::new(None));
    let res_cb = Arc::clone(&result);
    let mut req = HttpRequest::get("https://example.com/too-big");
    req.max_response_bytes = 2048;
    let _id = client.send(
        req,
        Box::new(move |r| {
            *res_cb.lock().expect("lock") = Some(r);
        }),
    );

    for _ in 0..20 {
        if result.lock().expect("lock").is_some() {
            break;
        }
        let _ = JsFuture::from(next_macrotask()).await;
    }

    let js_set_calls = restore_mock_fetch_and_read_spy(&spy);
    let err = result
        .lock()
        .expect("lock")
        .take()
        .expect("fetch callback must resolve")
        .expect_err("oversized body must fail");
    assert_eq!(err, NvModStatus::IoError);
    assert_eq!(
        js_set_calls, 0,
        "oversized body must copy 0 bytes into WASM"
    );
}
