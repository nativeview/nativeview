//! Uniform terminal plugin extension point ([`TuiTableSystem`], [`TuiPainter`],
//! [`TuiTableRegistry`]) for `nativeview-backend-tui`.
//!
//! `nativeview-backend-tui` has zero dependencies on any capability module. Opt-in module leaves
//! implement [`TuiTableSystem`] and register onto [`TuiTableRegistry`] (backed by
//! [`nativeview_compositor::RetainedTableRegistry`]).

mod control;
mod edit;
mod painter;
#[cfg(test)]
mod painter_tests;
mod pixel;
mod registry;

use core::future::Future;
use core::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::EditHandler;
use nativeview_store::{NodeId, NodeStore, NvTable, TableSet};
use nativeview_tables::tables::{Accessibility, Interaction, Layout, Typography, Visual};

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
/// interactive terminal control plugins so leaves never duplicate the same bitmask.
#[inline]
pub fn interactive_watched_slots() -> TableSet {
    TableSet(
        Visual::slot().bit()
            | Typography::slot().bit()
            | Interaction::slot().bit()
            | Layout::slot().bit(),
    )
}

/// Paint phase within a node's local op sequence where a [`TuiTableSystem`] draws.
pub use nativeview_compositor::PluginPaintPhase as TuiPaintPhase;

pub use self::control::{
    paint_dropdown_trigger_chrome, paint_trigger_label, DropdownTriggerStyle, TriggerTextSlot,
};
pub use self::painter::{is_node_rtl, TuiPainter};
pub use self::registry::{TuiMaskedSystemsIter, TuiTableRegistry, TuiTableSystemsIter};

/// Default [`TableSet`] watched by interactive terminal control plugins (`Visual | Typography |
/// Interaction | Layout | Accessibility`).
#[inline]
pub fn default_control_watched_slots() -> TableSet {
    TableSet(
        Visual::slot().bit()
            | Typography::slot().bit()
            | Interaction::slot().bit()
            | Layout::slot().bit()
            | Accessibility::slot().bit(),
    )
}

/// Uniform capability plugin trait for terminal cell rendering.
pub trait TuiTableSystem: CompositorTableSystem {
    /// Paints `node` into `painter` in node-local cell coordinates.
    ///
    /// Returns `false` when nothing was drawn (e.g. when deferring to visual children or when the
    /// node's table row is missing).
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool;

    /// Optional focused-node editing handler exposed by editable-control plugins.
    #[inline]
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        None
    }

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
    /// node-relative signed cell coordinates `(rel_col, rel_row)` within `bounds`.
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
