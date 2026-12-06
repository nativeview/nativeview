use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, NvModStatus};
use nativeview_clipboard::spec::{ClipboardAsyncBackend, ClipboardBackend};
use nativeview_system_env::spec::{SystemEnvBackend, decode_system_env_theme_changed};
use wasm_bindgen::prelude::*;

nativeview_clipboard::export_clipboard_web_host!(nativeview_clipboard::spec, "/clipboard_host.js");
nativeview_system_env::export_system_env_web_host!(nativeview_system_env::spec, "/system_env_host.js");

static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn log(s: String) {
    LOG.lock().unwrap().push(s);
}

#[wasm_bindgen]
pub fn take_log() -> Vec<String> {
    std::mem::take(&mut *LOG.lock().unwrap())
}

#[wasm_bindgen]
pub fn clip_write(text: &str) -> i32 {
    WebClipboardHost.write_text(text).err().map_or(0, NvModStatus::as_i32)
}

#[wasm_bindgen]
pub fn clip_read() -> String {
    format!("{:?}", WebClipboardHost.read_text())
}

#[wasm_bindgen]
pub fn clip_has() -> String {
    format!("{:?}", WebClipboardHost.has_text())
}

#[wasm_bindgen]
pub fn clip_read_async() -> Option<f64> {
    WebClipboardHost
        .read_text_async(Box::new(|r| log(format!("read_async {r:?}"))))
        .map(|id| id as f64)
}

#[wasm_bindgen]
pub fn clip_write_async(text: &str) -> Option<f64> {
    WebClipboardHost
        .write_text_async(text, Box::new(|r| log(format!("write_async {r:?}"))))
        .map(|id| id as f64)
}

#[wasm_bindgen]
pub fn clip_cancel(id: f64) {
    WebClipboardHost.cancel(id as u64);
}

#[wasm_bindgen]
pub fn pending() -> usize {
    nativeview_hybrid_web::pending_count()
}

unsafe extern "C" fn record(
    _ctx: *mut core::ffi::c_void,
    _target: nativeview_abi::SurfaceToken,
    _service: nativeview_abi::HostServiceId,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    log(format!("event {event_id} {:?}", decode_system_env_theme_changed(bytes).map(|e| e.snapshot)));
    0
}

#[wasm_bindgen]
pub fn env_install() {
    WebSystemEnvHost::install(NvDirectEventSink { sink_ctx: core::ptr::null_mut(), emit_fn: Some(record) });
}

#[wasm_bindgen]
pub fn env_theme() -> String {
    format!("{:?}", WebSystemEnvHost.get_theme())
}

#[wasm_bindgen]
pub fn env_locale() -> String {
    format!("{:?}", WebSystemEnvHost.get_locale())
}

// ---- call-cost comparison (ns per call, measured inside wasm by `driver.mjs`) -----------------

#[wasm_bindgen(inline_js = "
let shadow = 'x';
export function nv_inline_has() { return shadow !== null && shadow.length > 0; }
export function nv_inline_theme_flat(out) { out[0] = 2; out[1] = 1; out[2] = 1; out[3] = 0; out[4] = 0x11223344; out[5] = 1250; out[6] = 200; }
")]
extern "C" {
    fn nv_inline_has() -> bool;
    fn nv_inline_theme_flat(out: &mut [u32]);
}

/// `n` generated-glue `has_text` calls (one wasm -> JS crossing each).
#[wasm_bindgen]
pub fn glue_has_loop(n: u32) -> u32 {
    (0..n).filter(|_| WebClipboardHost.has_text() == Ok(true)).count() as u32
}

/// `n` hand-written `inline_js` calls of the same shape (the glue this replaces).
#[wasm_bindgen]
pub fn inline_has_loop(n: u32) -> u32 {
    (0..n).filter(|_| nv_inline_has()).count() as u32
}

/// `n` generated-glue `get_theme` calls: a 7-field struct read by one generated `nv_rd_` call.
#[wasm_bindgen]
pub fn glue_theme_loop(n: u32) -> u32 {
    (0..n).filter(|_| WebSystemEnvHost.get_theme().is_ok()).count() as u32
}

/// `n` flattened struct reads (fields written into a Rust slice), the alternative to `Reflect`.
#[wasm_bindgen]
pub fn flat_theme_loop(n: u32) -> u32 {
    let mut out = [0u32; 7];
    (0..n)
        .filter(|_| {
            nv_inline_theme_flat(&mut out);
            out[4] == 0x1122_3344
        })
        .count() as u32
}
