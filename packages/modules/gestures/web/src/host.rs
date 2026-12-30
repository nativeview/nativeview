//! [`GestureChain`] ancestor collector and [`WebGestureHost`] adapter for [`super::GestureCore`].

use nativeview_abi::{NodeId, SurfaceId, TimestampUs};
use nativeview_engine::tracker::PointerKey;
use nativeview_gestures::{GestureHost, GestureNodeFlags, MAX_ATTACHED_NODES};
use nativeview_store::NodeStore;

use crate::scene::GestureScene;

/// The gesture nodes of one DOM `data-nv-id` ancestor chain, innermost first, and the union of
/// their flags (decides `preventDefault()` before any recognizer runs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GestureChain {
    ids: [NodeId; MAX_ATTACHED_NODES],
    len: usize,
    flags: GestureNodeFlags,
}

impl Default for GestureChain {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl GestureChain {
    /// No gesture node.
    pub const EMPTY: Self = Self {
        ids: [NodeId::NULL; MAX_ATTACHED_NODES],
        len: 0,
        flags: GestureNodeFlags::empty(),
    };

    /// The gesture nodes among `ancestors` (innermost first) according to `scene`.
    pub fn collect(scene: &GestureScene, ancestors: impl IntoIterator<Item = NodeId>) -> Self {
        let mut chain = Self::EMPTY;
        for id in ancestors {
            chain.visit(scene, id);
        }
        chain
    }

    /// Appends `id` (the next ancestor outwards) when `scene` has a gesture row for it; nodes
    /// beyond the engine's [`MAX_ATTACHED_NODES`] are ignored.
    pub fn visit(&mut self, scene: &GestureScene, id: NodeId) {
        if let Some(flags) = scene.flags(id)
            && self.len < MAX_ATTACHED_NODES
        {
            self.ids[self.len] = id;
            self.len += 1;
            self.flags = self.flags.union(flags);
        }
    }

    /// The gesture nodes, innermost first.
    #[inline]
    pub fn ids(&self) -> &[NodeId] {
        &self.ids[..self.len]
    }

    /// The union of their flags.
    #[inline]
    pub fn flags(&self) -> GestureNodeFlags {
        self.flags
    }

    /// The innermost gesture node.
    #[inline]
    pub fn hit(&self) -> Option<NodeId> {
        self.ids().first().copied()
    }
}

/// The browser seen by the engine during one callback. The browser owns scrolling (decided by
/// `touch-action` before any script runs); a cancelled long-press menu suppresses `contextmenu`
/// while the contact lasts, and a recognizer takeover arms one-shot suppression of the derived
/// pointer `click` so a finished drag never synthesizes an `on_press`.
pub struct WebGestureHost<'a> {
    pub(crate) store: &'a NodeStore,
    pub(crate) surface: SurfaceId,
    pub(crate) hit: Option<NodeId>,
    pub(crate) viewport: [f32; 2],
    pub(crate) block_menu: &'a mut bool,
    pub(crate) suppress_click: &'a mut bool,
}

impl std::fmt::Debug for WebGestureHost<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebGestureHost")
            .field("surface", &self.surface)
            .field("hit", &self.hit)
            .field("viewport", &self.viewport)
            .finish_non_exhaustive()
    }
}

impl GestureHost for WebGestureHost<'_> {
    fn store(&self) -> &NodeStore {
        self.store
    }

    fn surface(&self) -> SurfaceId {
        self.surface
    }

    fn hit(&self) -> Option<NodeId> {
        self.hit
    }

    fn viewport(&self) -> [f32; 2] {
        self.viewport
    }

    fn scroll_pending(&self, _key: PointerKey) -> bool {
        false
    }

    fn cancel_scroll(&mut self) {}

    fn cancel_context_menu(&mut self, _key: PointerKey) {
        *self.block_menu = true;
    }

    fn take_over(&mut self, _key: PointerKey, _timestamp: TimestampUs) {
        *self.suppress_click = true;
    }
}
