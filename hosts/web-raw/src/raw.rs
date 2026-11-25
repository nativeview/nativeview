use core::cell::UnsafeCell;

use nve_abi::FrameId;
use nve_engine::NveApp;

use crate::App;

/// Single-threaded wasm global state (wasm32-unknown-unknown has exactly one thread).
struct Host {
    app: Option<App>,
    frame_id: FrameId,
    frame_len: usize,
    events: Vec<u8>,
}

struct Global(UnsafeCell<Host>);
// SAFETY: wasm32-unknown-unknown without atomics is single-threaded; every export runs to
// completion before JS can re-enter.
unsafe impl Sync for Global {}

static HOST: Global = Global(UnsafeCell::new(Host {
    app: None,
    frame_id: 0,
    frame_len: 0,
    events: Vec::new(),
}));

#[inline(always)]
fn host() -> &'static mut Host {
    // SAFETY: see `Global`; no export holds this reference across a call back into JS.
    unsafe { &mut *HOST.0.get() }
}

fn render(h: &mut Host) -> *const u8 {
    let Some(app) = h.app.as_mut() else {
        return core::ptr::null();
    };
    h.frame_id += 1;
    let bytes = app.render(h.frame_id);
    h.frame_len = bytes.len();
    bytes.as_ptr()
}

// `hybrid`: the same exports through wasm-bindgen (raw pointers cross as `usize`).
#[cfg(all(feature = "hybrid", target_arch = "wasm32"))]
mod hybrid {
    use wasm_bindgen::prelude::wasm_bindgen;

    #[wasm_bindgen]
    pub fn nve_init(surface_id: u32) -> usize {
        super::nve_init(surface_id) as usize
    }
    #[wasm_bindgen]
    pub fn nve_events(cap: usize) -> usize {
        super::nve_events(cap) as usize
    }
    #[wasm_bindgen]
    pub fn nve_dispatch(len: usize) -> usize {
        super::nve_dispatch(len) as usize
    }
    #[wasm_bindgen]
    pub fn nve_frame_len() -> usize {
        super::nve_frame_len()
    }
}

#[cfg_attr(not(feature = "hybrid"), unsafe(no_mangle))]
pub extern "C" fn nve_init(surface_id: u32) -> *const u8 {
    let h = host();
    h.app = Some(App::create(surface_id));
    h.frame_id = 0;
    render(h)
}

#[cfg_attr(not(feature = "hybrid"), unsafe(no_mangle))]
pub extern "C" fn nve_events(cap: usize) -> *mut u8 {
    let h = host();
    h.events.clear();
    h.events.resize(cap, 0);
    h.events.as_mut_ptr()
}

/// The EventRing bytes JS wrote go to `NveApp::dispatch_events` as-is: no host-side decode/copy.
#[cfg_attr(not(feature = "hybrid"), unsafe(no_mangle))]
pub extern "C" fn nve_dispatch(len: usize) -> *const u8 {
    let h = host();
    let len = len.min(h.events.len());
    let handled = match h.app.as_mut() {
        Some(app) => app.dispatch_events(&h.events[..len]),
        None => false,
    };
    if handled { render(h) } else { core::ptr::null() }
}

#[cfg_attr(not(feature = "hybrid"), unsafe(no_mangle))]
pub extern "C" fn nve_frame_len() -> usize {
    host().frame_len
}
