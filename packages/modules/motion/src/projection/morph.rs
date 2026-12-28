//! Shared-surface authoring over the regular projection engine.

use nativeview_abi::{Key64, NodeId};

use super::{LayoutAnimMode, LayoutProjection, ProjectionEngine, SharedElementConfig};

/// A reusable identity and transition for a surface that changes owner or bounds.
/// Write [`Self::projection`] on each owner. All owners use the same projection clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SharedSurfaceMorph {
    projection: LayoutProjection,
    blur: bool,
}

impl SharedSurfaceMorph {
    /// A shared surface whose same-node changes also animate bounds.
    pub const fn new(layout_id: Key64) -> Self {
        Self {
            projection: LayoutProjection { layout_id, ..LayoutProjection::new(LayoutAnimMode::Bounds) },
            blur: false,
        }
    }

    /// Configures layer, content fitting, cross-fade and reduced-motion behavior.
    #[must_use]
    pub const fn shared(mut self, config: SharedElementConfig) -> Self {
        self.projection.shared = config;
        self
    }

    /// Enables an optional two-pixel blur at the middle of the flight.
    #[must_use]
    pub const fn bridge_blur(mut self, enabled: bool) -> Self {
        self.blur = enabled;
        self
    }

    /// The regular shared-element projection spec for each owner.
    pub const fn projection(self) -> LayoutProjection {
        self.projection
    }

    /// Blur radius for a filter channel sampled with the same flight as the surface.
    /// Both endpoints, idle frames and reduced motion use no blur.
    pub fn blur_px(self, engine: &ProjectionEngine, node: NodeId) -> f32 {
        if !self.blur || engine.reduced { return 0.0; }
        let Some(n) = engine.slot_of(node).and_then(|slot| engine.node(slot)) else { return 0.0 };
        if n.spec.layout_id != self.projection.layout_id { return 0.0; }
        let Some(f) = engine.display_flight(n) else { return 0.0 };
        let t = f.progress();
        2.0 * (4.0 * t * (1.0 - t))
    }
}
