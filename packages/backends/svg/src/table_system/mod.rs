//! Uniform plugin extension point ([`SvgTableSystem`], [`SvgPainter`], [`SvgTableRegistry`])
//! for `nativeview-backend-svg`.
//!
//! `nativeview-backend-svg` has zero dependencies on any capability module. Opt-in module leaves
//! implement [`SvgTableSystem`] and register onto [`SvgTableRegistry`] (backed by
//! [`nativeview_compositor::RetainedTableRegistry`]).

mod cache;
mod painter;
mod registry;

use nativeview_compositor::CompositorTableSystem;
use nativeview_store::{NodeId, NodeStore};

/// Paint phase within a node's local op sequence where an [`SvgTableSystem`] draws.
pub use nativeview_compositor::PluginPaintPhase as SvgPaintPhase;

pub use self::cache::FragmentCache;
pub use self::painter::SvgPainter;
pub use self::registry::{SvgMaskedSystemsIter, SvgTableRegistry, SvgTableSystemsIter};

/// Uniform capability plugin trait for standalone vector document export.
pub trait SvgTableSystem: CompositorTableSystem {
    /// Paints `node` into `painter` in node-local logical coordinates `(0, 0, width, height)`.
    ///
    /// Returns `false` when nothing was drawn (e.g. when the node's table row or resource is
    /// absent).
    fn paint(&self, store: &NodeStore, node: NodeId, painter: &mut SvgPainter<'_>) -> bool;
}
