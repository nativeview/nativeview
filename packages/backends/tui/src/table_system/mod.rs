//! Uniform terminal plugin extension point ([`TuiTableSystem`], [`TuiPainter`],
//! [`TuiTableRegistry`]) for `nativeview-backend-tui`.
//!
//! `nativeview-backend-tui` has zero dependencies on any capability module. Opt-in module leaves
//! implement [`TuiTableSystem`] and register onto [`TuiTableRegistry`] (backed by
//! [`nativeview_compositor::RetainedTableRegistry`]).

mod cache;
mod control;
mod draw;
mod edit;
mod painter;
#[cfg(test)]
mod painter_tests;
mod pixel;
mod registry;
mod store;

use core::future::Future;
use core::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use nativeview_compositor::CompositorTableSystem;
use nativeview_store::{NodeId, NodeStore};

use crate::units::CellRect;

struct ThreadWaker(Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// Polls `future` to completion on the current thread using `thread::park`/`unpark`.
///
/// Shared by optional headless `wgpu` TUI leaf adapters (`shader/tui`, `gpu-canvas/tui`) so
/// blocking device/adapter/error-scope queries never duplicate executor boilerplate.
pub fn block_on<F: Future>(future: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut fut = pin!(future);
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            Poll::Pending => thread::park(),
        }
    }
}

/// Standard `watched_slots()` set (`Visual | Typography | Interaction | Layout`) shared by
/// interactive control plugins across backends.
pub use nativeview_tables::tables::interactive_watched_slots;

/// Default [`nativeview_store::TableSet`] watched by interactive control plugins (`Visual |
/// Typography | Interaction | Layout | Accessibility`).
pub use nativeview_tables::tables::default_control_watched_slots;

/// Returns `true` when `node` or its nearest explicit ancestor resolves `Layout::direction` to
/// `Direction::Rtl`.
pub use nativeview_tables::tables::is_node_rtl;

/// Paint phase within a node's local op sequence where a [`TuiTableSystem`] draws.
pub use nativeview_compositor::PluginPaintPhase as TuiPaintPhase;

pub use self::cache::{TuiRasterCache, TuiRasterCacheState};
pub use self::control::{
    paint_dropdown_trigger_chrome, paint_trigger_label, DropdownTriggerStyle, TriggerTextSlot,
};
pub use self::painter::{node_content_rect, TuiPainter};
pub use self::registry::{TuiMaskedSystemsIter, TuiTableRegistry, TuiTableSystemsIter};

/// Uniform capability plugin trait for terminal cell rendering.
pub trait TuiTableSystem: CompositorTableSystem {
    /// Paints `node` into `painter` in node-local cell coordinates.
    ///
    /// Returns `false` when nothing was drawn (e.g. when deferring to visual children or when the
    /// node's table row is missing).
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool;

    /// System-level prefilter indicating [`Self::is_time_varying`] may return `true` for some
    /// live nodes (e.g. indeterminate or timer-interval indicators).
    #[inline]
    fn may_be_time_varying(&self) -> bool {
        false
    }

    /// Returns `true` when `node` currently depends on wall-clock time and requires periodic
    /// animation repaints. Systems overriding this MUST also return `true` from
    /// [`Self::may_be_time_varying`].
    #[inline]
    fn is_time_varying(&self, _store: &NodeStore, _node: NodeId) -> bool {
        false
    }

    /// Optional monotonic epoch bumped when external time-varying state (such as video playback
    /// or camera streaming) toggles outside `NodeStore` commits, allowing [`crate::TuiBackend`]
    /// to re-enroll idle nodes without requiring a store mutation.
    #[inline]
    fn time_varying_state_epoch(&self) -> u64 {
        0
    }

    /// Optional cell-quantized `(norm_x, norm_y)` override for pointer events targeting `node` at
    /// content-relative signed cell coordinates `(rel_col, rel_row)` within `bounds` (the node's
    /// content rectangle inset by `Layout` padding and explicit `Visual` border).
    #[inline]
    fn cell_pointer_norm(
        &self,
        _store: &NodeStore,
        _node: NodeId,
        _rel_col: i32,
        _rel_row: i32,
        _bounds: CellRect,
    ) -> Option<(f32, f32)> {
        None
    }
}
