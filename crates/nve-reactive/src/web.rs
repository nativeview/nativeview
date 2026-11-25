//! Raw wasm boundary (the boundary track's `hosts/web-raw` ABI): zero imports, four exports,
//! `nve_dom.js` reads each CommandBuffer straight out of linear memory.
//!
//! - `nve_init(surface_id) -> frame_ptr`
//! - `nve_events(cap) -> ptr` (scratch for one EventRing)
//! - `nve_dispatch(len) -> frame_ptr | 0`
//! - `nve_frame_len() -> len`

use core::cell::UnsafeCell;

use crate::{Surface, View};

struct Host {
    surface: Option<Surface>,
    frame_id: u64,
    frame_len: usize,
    events: Vec<u8>,
}

struct Global(UnsafeCell<Host>);
// SAFETY: wasm32-unknown-unknown without atomics is single-threaded; exports run to completion.
unsafe impl Sync for Global {}

static HOST: Global = Global(UnsafeCell::new(Host { surface: None, frame_id: 0, frame_len: 0, events: Vec::new() }));

#[allow(clippy::mut_from_ref)]
fn host() -> &'static mut Host {
    // SAFETY: see `Global`; no export keeps this reference across a call into JS.
    unsafe { &mut *HOST.0.get() }
}

fn render(h: &mut Host) -> *const u8 {
    let Some(s) = h.surface.as_mut() else { return core::ptr::null() };
    h.frame_id += 1;
    let bytes = s.render(h.frame_id);
    h.frame_len = bytes.len();
    bytes.as_ptr()
}

#[doc(hidden)]
pub fn init(surface_id: u32, app: fn() -> View) -> *const u8 {
    let h = host();
    h.surface = Some(Surface::new(surface_id, app));
    render(h)
}

#[doc(hidden)]
pub fn events(cap: usize) -> *mut u8 {
    let h = host();
    h.events.clear();
    h.events.resize(cap, 0);
    h.events.as_mut_ptr()
}

#[doc(hidden)]
pub fn dispatch(len: usize) -> *const u8 {
    let h = host();
    let len = len.min(h.events.len());
    let handled = match h.surface.as_mut() {
        Some(s) => s.dispatch(&h.events[..len]),
        None => false,
    };
    if handled { render(h) } else { core::ptr::null() }
}

#[doc(hidden)]
pub fn frame_len() -> usize {
    host().frame_len
}
