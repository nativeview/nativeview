//! Uniform terminal plugin extension point ([`TuiTableSystem`], [`TuiPainter`],
//! [`TuiTableRegistry`]) for `nativeview-backend-tui`.
//!
//! `nativeview-backend-tui` has zero dependencies on any capability module. Opt-in module leaves
//! implement [`TuiTableSystem`] and register onto [`TuiTableRegistry`] (backed by
//! [`nativeview_compositor::RetainedTableRegistry`]).

mod edit;
mod painter;
mod registry;

use nativeview_compositor::CompositorTableSystem;
use nativeview_layout::EditHandler;
use nativeview_store::{NodeId, NodeStore};

/// Paint phase within a node's local op sequence where a [`TuiTableSystem`] draws.
pub use nativeview_compositor::PluginPaintPhase as TuiPaintPhase;

pub use self::painter::TuiPainter;
pub use self::registry::{TuiMaskedSystemsIter, TuiTableRegistry, TuiTableSystemsIter};

/// Uniform capability plugin trait for terminal cell rendering.
pub trait TuiTableSystem: CompositorTableSystem {
    /// Paints `node` into `painter` in node-local cell coordinates.
    ///
    /// Returns `false` when nothing was drawn (e.g. when deferring to visual children or when the
    /// node's table row is missing).
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut TuiPainter<'_>) -> bool;

    /// Optional focused-node editing handler exposed by editable-control plugins.
    fn edit_handler(&self) -> Option<&dyn EditHandler> {
        None
    }
}
