#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Web leaf of [`nativeview_gestures`]: [`WebGestureSystem`] runs the same
//! [`GestureEngineState`] the native hosts run, fed from browser input.
//!
//! - **`touch-action`**: every gesture node gets the CSS `touch-action` its gestures derive
//!   ([`nativeview_gestures::derived_touch_action`]) unless it sets
//!   `Interaction::touch_action` itself, so the browser keeps scrolling what the gestures do not
//!   claim and delivers the rest as pointer events.
//! - **Input**: W3C pointer events, `wheel` with `ctrlKey` (trackpad pinch in Chrome, Edge and
//!   Firefox) and Safari's `gesturestart` / `gesturechange` / `gestureend` become pointer and
//!   `Magnify` / `Rotate` samples. A ctrl+wheel or Safari pinch over a pinch node calls
//!   `preventDefault()` synchronously, so the page does not zoom.
//! - **Output**: recognized gestures are the 64-byte `NV_TABLE_GESTURE` events of every other
//!   host, queued into the backend's event queue.
//! - **Idle cost**: without `nv.gesture` rows on the surface, no listener and no timer exists.
//!   Engine deadlines (long press, double-tap windows) and the end of a wheel pinch share one
//!   `setTimeout` / `requestAnimationFrame`, armed only while something is due.
//!
//! ```
//! use nativeview_backend_web::WebBackend;
//!
//! let mut backend = WebBackend::new();
//! let commands = nativeview_gestures_web::install_gestures_web(&mut backend);
//! # let _ = commands;
//! ```

#![warn(missing_docs)]

mod core;
#[cfg(target_arch = "wasm32")]
mod dom;
mod scene;
mod touch;
pub mod trackpad;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};

use nativeview_backend_web::{WebBackend, WebSystemCommitCtx, WebTableCaps, WebTableSystem};
use nativeview_gestures::{GestureCommandQueue, GestureEngineState, GestureTable};
use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

pub use crate::core::{GestureChain, GestureCore, MAX_CONTACTS, WebGestureHost};
pub use crate::scene::{GestureScene, RowChange};
pub use crate::touch::{gesture_touch_action, write_touch_action_css};

/// `WebTableSystem` for `nv.gesture` (see the crate docs). Clones share one [`GestureCore`].
#[derive(Debug, Clone)]
pub struct WebGestureSystem {
    core: Arc<Mutex<GestureCore>>,
    /// The DOM driver dropped its listeners while idle; the next listener sync re-attaches.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    released: Arc<AtomicBool>,
}

impl Default for WebGestureSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl WebGestureSystem {
    /// A system with the built-in custom recognizer kinds.
    pub fn new() -> Self {
        Self::with_engine(GestureEngineState::new())
    }

    /// A system running `engine` (custom kinds registered, settings installed).
    pub fn with_engine(engine: GestureEngineState) -> Self {
        Self {
            core: Arc::new(Mutex::new(GestureCore::new(engine))),
            released: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The engine's command queue (`GestureStateManager`).
    pub fn commands(&self) -> GestureCommandQueue {
        self.lock().engine().commands()
    }

    /// The shared core (tests, diagnostics).
    pub fn lock(&self) -> MutexGuard<'_, GestureCore> {
        self.core.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl WebTableSystem for WebGestureSystem {
    fn slot(&self) -> TableSlot {
        GestureTable::slot()
    }

    fn priority(&self) -> u8 {
        10
    }

    fn capabilities(&self) -> WebTableCaps {
        WebTableCaps::REMOVE_NODE | WebTableCaps::INLINE_CSS | WebTableCaps::ROOT_LISTENERS
    }

    fn write_inline_css(&self, store: &NodeStore, node: NodeId, out: &mut String) {
        write_touch_action_css(store, node, out);
    }

    fn commit_node(
        &self,
        _ctx: &mut WebSystemCommitCtx<'_>,
        store: &NodeStore,
        node: NodeId,
        _dirty_words: u32,
    ) {
        self.lock().sync_row(store, node);
    }

    fn remove_node(&self, _ctx: &mut WebSystemCommitCtx<'_>, node: NodeId) {
        self.lock().remove_row(node);
    }

    fn reset(&self) {
        self.lock().reset();
    }

    #[cfg(target_arch = "wasm32")]
    fn sync_root_listeners(&self, ctx: &mut nativeview_backend_web::WebRootEventsCtx<'_>) {
        dom::sync_root_listeners(self, ctx);
    }
}

/// Registers a [`WebGestureSystem`] on `backend`, returning its command queue.
pub fn install_gestures_web(backend: &mut WebBackend) -> GestureCommandQueue {
    let system = WebGestureSystem::new();
    // Published before any input so manual gestures attached through the view layer find it.
    system.lock().publish(backend.surface_id());
    let commands = system.commands();
    backend.register_table_system(system);
    commands
}

#[cfg(test)]
mod tests;
