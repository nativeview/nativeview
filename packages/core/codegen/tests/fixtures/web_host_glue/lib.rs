use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, NvModStatus};
use nativeview_clipboard::spec::{ClipboardAsyncBackend, ClipboardBackend};
use nativeview_system_env::spec::{SystemEnvBackend, decode_system_env_theme_changed};
use wasm_bindgen::prelude::*;

mod app_scene;

nativeview_clipboard::export_clipboard_web_host!(
    nativeview_clipboard::spec,
    "/clipboard_host.js", files = ["/nv_clipboard_policy.generated.js"],
);
nativeview_system_env::export_system_env_web_host!(nativeview_system_env::spec, "/system_env_host.js");
glue_fixture::export_probe_web_host!(
    glue_fixture::spec,
    "/probe.js",
    files = ["/extra.js"],
    config = glue_fixture::ProbeConfig { name: "cfg".to_owned(), scale: 3 }
);

/// Clipboard through its service: the spec contract (`ClipboardRules`) wraps the browser host.
fn clip() -> nativeview_clipboard::ClipboardService {
    nativeview_clipboard::ClipboardService::new(std::sync::Arc::new(WebClipboardHost))
}

thread_local! {
    static SUBSCRIPTIONS: std::cell::RefCell<Vec<nativeview_hybrid_web::EventSubscription>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn recording_sink() -> NvDirectEventSink {
    NvDirectEventSink { sink_ctx: core::ptr::null_mut(), emit_fn: Some(record) }
}
glue_fixture::export_faulty_web_host!(glue_fixture::spec, "/probe.js");
glue_fixture::export_nested_web_host!(glue_fixture::spec, "/probe.js");
glue_fixture::export_batcher_web_host!(glue_fixture::spec, "/probe.js");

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
    clip().write_text(text).err().map_or(0, NvModStatus::as_i32)
}

#[wasm_bindgen]
pub fn clip_read() -> String {
    format!("{:?}", clip().read_text())
}

#[wasm_bindgen]
pub fn clip_has() -> String {
    format!("{:?}", clip().has_text())
}

#[wasm_bindgen]
pub fn clip_read_async() -> Option<f64> {
    clip()
        .read_text_async(Box::new(|r| log(format!("read_async {r:?}"))))
        .map(|id| id as f64)
}

#[wasm_bindgen]
pub fn clip_write_async(text: &str) -> Option<f64> {
    clip()
        .write_text_async(text, Box::new(|r| log(format!("write_async {r:?}"))))
        .map(|id| id as f64)
}

#[wasm_bindgen]
pub fn clip_cancel(id: f64) {
    clip().cancel(id as u64);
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
    WebSystemEnvHost::install().expect("install system-env host");
    let sub = WebSystemEnvHost::subscribe(recording_sink(), nativeview_abi::SurfaceToken::NULL).expect("subscribe");
    SUBSCRIPTIONS.with(|s| s.borrow_mut().push(sub));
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

// ---- review hardening: bytes kept by JS, surface events, f32, strict returns, throwing factory ----

fn surface() -> nativeview_abi::SurfaceToken {
    nativeview_abi::SurfaceToken::new(nativeview_abi::SurfaceId::ROOT, 3)
}

/// The host keeps the bytes; Rust then overwrites its buffer: the kept copy must be unchanged.
#[wasm_bindgen]
pub fn probe_keep_then_overwrite() -> String {
    use glue_fixture::ProbeBackend;
    let mut buf = vec![1u8, 2, 3, 4];
    let host = WebProbeHost::install().expect("install probe host");
    let sub = WebProbeHost::subscribe(recording_sink(), nativeview_abi::SurfaceToken::NULL).expect("subscribe");
    SUBSCRIPTIONS.with(|s| s.borrow_mut().push(sub));
    host.keep_bytes(surface(), &buf).expect("keep_bytes");
    buf.iter_mut().for_each(|b| *b = 0);
    drop(buf);
    let _churn: Vec<Vec<u8>> = (0..64).map(|i| vec![0xAA; 1024 + i]).collect();
    format!("{:?}", host.kept_sum(surface()))
}

#[wasm_bindgen]
pub fn probe_volume(v: f32) -> String {
    format!("{:?}", glue_fixture::ProbeService::new(std::sync::Arc::new(WebProbeHost)).volume(surface(), v))
}

#[wasm_bindgen]
pub fn probe_config_scale() -> String {
    format!("{:?}", glue_fixture::ProbeBackend::config_scale(&WebProbeHost, surface()))
}

#[wasm_bindgen]
pub fn probe_returns() -> String {
    use glue_fixture::ProbeBackend;
    let h = WebProbeHost;
    format!("{:?}|{:?}|{:?}|{:?}", h.count(surface()), h.label(surface()), h.maybe(surface()), h.flag(surface()))
}

#[wasm_bindgen]
pub fn faulty_ping() -> String {
    format!("{:?}", glue_fixture::FaultyBackend::ping(&WebFaultyHost))
}

#[wasm_bindgen]
pub fn batch_total() -> String {
    use glue_fixture::BatcherBackend;
    let mut b = glue_fixture::BatcherBatch::new();
    b.add(2);
    b.add(40);
    let bytes = b.batch_bytes().expect("batch bytes").to_vec();
    let run = WebBatcherHost.execute_batch(&bytes);
    format!("{run:?}|{:?}", WebBatcherHost.total())
}

// ---- lifecycle coverage ----

/// Lazily creates the probe host (no subscriber yet): its events object reaches no sink.
#[wasm_bindgen]
pub fn probe_lazy() -> String {
    format!("{:?}", glue_fixture::ProbeBackend::flag(&WebProbeHost, surface()))
}

#[wasm_bindgen]
pub fn probe_submit() {
    use glue_fixture::{ProbeBackend, ProbeInput::*};
    for input in [Clear, Value(255), Range(-1, 2), Named { config_name: "a".into(), enabled: true }] {
        WebProbeHost.submit(surface(), input).unwrap();
    }
}

#[wasm_bindgen]
pub fn probe_echo_mix() -> String {
    let cfg = glue_fixture::ProbeConfig { name: "n".to_owned(), scale: 2 };
    format!("{:?}", glue_fixture::ProbeBackend::echo_mix(&WebProbeHost, surface(), cfg, vec![1, 2, 3], None, u64::MAX))
}

/// A host method that calls `install()` while the host call is running.
#[wasm_bindgen]
pub fn probe_reinstall_inside() -> String {
    format!("{:?}", glue_fixture::ProbeBackend::reinstall_inside(&WebProbeHost, surface()))
}

#[wasm_bindgen]
pub fn probe_reinstall() -> i32 {
    WebProbeHost::install().map_or_else(|s| s.as_i32(), |_| 0)
}

#[wasm_bindgen]
pub fn nested_install() -> i32 {
    WebNestedHost::install().map_or_else(|s| s.as_i32(), |_| 0)
}

#[wasm_bindgen]
pub fn nested_ping() -> String {
    format!("{:?}", glue_fixture::NestedBackend::ping(&WebNestedHost))
}

#[wasm_bindgen]
pub fn clip_reinstall() -> i32 {
    WebClipboardHost::install().map_or_else(|s| s.as_i32(), |_| 0)
}

/// Starts `slow(settle)` on the probe's surface; the result lands in the log.
#[wasm_bindgen]
pub fn probe_slow(settle: bool) {
    let _ = glue_fixture::ProbeAsyncBackend::slow(&WebProbeHost, surface(), settle, Box::new(|r| log(format!("slow {r:?}"))));
}

#[wasm_bindgen]
pub fn probe_teardown() {
    glue_fixture::ProbeBackend::on_surface_teardown(&WebProbeHost, surface());
}
