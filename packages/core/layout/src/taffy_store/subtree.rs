//! Subtree-scoped layout for off-screen or hoisted overlays (e.g. context-menu previews and
//! accessories) that measure intrinsically or fill an explicit target box without mutating
//! `NodeStore`.

use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_store::{NodeId, NodeStore};
use taffy::geometry::Size;
use taffy::style::AvailableSpace;

use super::TaffyStoreLayout;

/// How [`TaffyStoreLayout::compute_layout_with_interaction`] sizes the layout root against
/// `viewport`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum RootSizing {
    /// Standard surface layout: root fills `viewport` (`AvailableSpace::Definite`).
    #[default]
    FillViewport,
    /// Intrinsic shrink-wrap sizing (`AvailableSpace::MaxContent` on both axes).
    Intrinsic,
    /// Width-bounded intrinsic sizing (`Definite(viewport.width)` × `MaxContent`).
    ConstrainWidth,
}

impl RootSizing {
    #[inline]
    pub(super) const fn fills_viewport(self) -> bool {
        matches!(self, Self::FillViewport)
    }

    #[inline]
    pub(super) const fn available_space(self, viewport: Viewport) -> Size<AvailableSpace> {
        match self {
            Self::FillViewport => Size {
                width: AvailableSpace::Definite(viewport.width),
                height: AvailableSpace::Definite(viewport.height),
            },
            Self::Intrinsic => Size {
                width: AvailableSpace::MaxContent,
                height: AvailableSpace::MaxContent,
            },
            Self::ConstrainWidth => Size {
                width: AvailableSpace::Definite(viewport.width),
                height: AvailableSpace::MaxContent,
            },
        }
    }
}

impl TaffyStoreLayout {
    /// Lays out the live subtree rooted at `root` using this engine's `TextMeasurer`,
    /// `MediaEnv`, and `LeafMeasureHook`s, returning `root`'s committed [`LayoutRect`] at
    /// `(0, 0)`.
    ///
    /// - When `fill_bounds` is `true`, `root` fills `bounds` (used for stretched or explicitly
    ///   sized previews and accessories).
    /// - When `fill_bounds` is `false`, `root` sizes intrinsically (`MaxContent`), falling back
    ///   to width-bounded wrapping when its intrinsic width exceeds `bounds.0`.
    pub fn compute_subtree_layout(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        bounds: (f32, f32),
        fill_bounds: bool,
        scale_factor: f32,
        interaction: Option<&InteractionTracker>,
    ) -> Option<LayoutRect> {
        if !store.is_live(root) {
            return None;
        }
        let max_w = if bounds.0.is_finite() && bounds.0 > 0.0 { bounds.0 } else { 1.0 };
        let max_h = if bounds.1.is_finite() && bounds.1 > 0.0 { bounds.1 } else { 1.0 };
        let vp = Viewport { width: max_w, height: max_h, scale_factor };
        let prev_sizing = self.root_sizing;

        self.root_sizing = if fill_bounds {
            RootSizing::FillViewport
        } else {
            RootSizing::Intrinsic
        };
        self.invalidate_all(store);
        let _ = self.compute_layout_with_interaction(store, root, vp, interaction);
        let mut rect = self.layout_of(root);

        if !fill_bounds && let Some(r) = rect && r.width > max_w + 0.5 {
            self.root_sizing = RootSizing::ConstrainWidth;
            self.invalidate_all(store);
            let _ = self.compute_layout_with_interaction(store, root, vp, interaction);
            rect = self.layout_of(root);
        }

        self.root_sizing = prev_sizing;
        rect
    }
}
