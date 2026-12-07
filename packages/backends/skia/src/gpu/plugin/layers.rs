//! Bounded removed-node log ([`RemovedNodeLog`]) and post-scene overlay layers ([`PaintLayer`],
//! [`FramePaintLayers`]) shared across Skia presenters and plugin picture caches.

use nativeview_store::NodeId;

/// Most removed nodes a [`RemovedNodeLog`] keeps; a presenter that falls further behind clears its
/// plugin pictures instead of forgetting them one by one.
pub(crate) const REMOVED_NODE_LOG_CAP: usize = 4096;

/// Position of a presenter in a [`RemovedNodeLog`]: which log (a registry and backend reset start a
/// new one) and how many removals it has already applied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemovedNodeCursor {
    log: u64,
    seq: u64,
}

/// Bounded log of nodes removed from the store, so every presenter-owned plugin picture cache
/// drops the pictures of removed nodes on its next frame instead of keeping them until LRU
/// eviction or slot reuse.
#[derive(Debug)]
pub struct RemovedNodeLog {
    id: u64,
    /// Sequence number of `nodes[0]`.
    start: u64,
    nodes: Vec<NodeId>,
}

impl RemovedNodeLog {
    pub(crate) fn new() -> Self {
        Self {
            id: crate::next_plugin_epoch(),
            start: 0,
            nodes: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, node: NodeId) {
        if self.nodes.len() == REMOVED_NODE_LOG_CAP {
            let dropped = REMOVED_NODE_LOG_CAP / 2;
            self.nodes.drain(..dropped);
            self.start += dropped as u64;
        }
        self.nodes.push(node);
    }

    /// The cursor after every logged removal.
    #[inline]
    pub fn end(&self) -> RemovedNodeCursor {
        RemovedNodeCursor {
            log: self.id,
            seq: self.start + self.nodes.len() as u64,
        }
    }

    /// Nodes removed after `cursor`, or `None` when `cursor` belongs to another log or the log
    /// already dropped part of the range (the caller must then forget everything).
    #[inline]
    pub fn since(&self, cursor: RemovedNodeCursor) -> Option<&[NodeId]> {
        if cursor.log != self.id || cursor.seq < self.start {
            return None;
        }
        self.nodes.get((cursor.seq - self.start) as usize..)
    }
}

/// Post-scene Skia canvas overlay hook (e.g. layout inspector, drag ghost, HUD banner).
///
/// Hosts hold optional overlay state behind an `Option<Box<...>>` (8 B, 1 branch when idle) and
/// pass active layers to GPU/CPU presenters via [`FramePaintLayers`].
pub trait PaintLayer: Send + Sync {
    /// Paints this overlay onto `canvas` in physical pixel coordinates; `scale_factor` is the
    /// sanitized display scale factor.
    fn paint(&self, canvas: &skia_safe::Canvas, scale_factor: f32);
}

impl PaintLayer for () {
    #[inline]
    fn paint(&self, _canvas: &skia_safe::Canvas, _scale_factor: f32) {}
}

/// Borrowed post-scene overlay layers painted on top of a frame (`hud_banner` + [`PaintLayer`]s).
#[derive(Default, Clone, Copy)]
pub struct FramePaintLayers<'a> {
    /// Optional translucent developer HUD banner drawn in the top-left corner.
    pub hud_banner: Option<&'a str>,
    /// Ordered post-scene [`PaintLayer`] overlays painted after the retained scene.
    pub layers: &'a [&'a dyn PaintLayer],
}

impl<'a> FramePaintLayers<'a> {
    /// Creates a [`FramePaintLayers`] bundle with an optional HUD banner and slice of overlay layers.
    #[inline]
    pub const fn new(hud_banner: Option<&'a str>, layers: &'a [&'a dyn PaintLayer]) -> Self {
        Self { hud_banner, layers }
    }

    /// Creates a [`FramePaintLayers`] bundle carrying only an optional developer HUD banner.
    #[inline]
    pub const fn hud(hud_banner: Option<&'a str>) -> Self {
        Self {
            hud_banner,
            layers: &[],
        }
    }
}
