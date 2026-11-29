//! Uniform plugin system (`SkiaTableSystem` + `SkiaTableRegistry`) for `nve-backend-skia`.
//!
//! `nve-backend-skia` has **zero dependencies** on any capability module (`svg`, `canvas`, or 3P
//! plugins). Thin leaf crates (`nve-svg-skia`, `nve-canvas-skia`, 3P crates) implement
//! [`SkiaTableSystem`] and register onto a [`SkiaTableRegistry`].
//!
//! Plugins draw only through the Skia API ([INV:plugins-native-skia]): the renderer hands each
//! plugin a [`PluginCanvas`] whose drawing it records into a `skia_safe::Picture`, caches per node
//! and replays every frame. There is no plugin pixel buffer and no CPU-to-texture upload.

use std::cell::Cell;
use std::sync::Arc;

use nve_abi::EventBatchBuf;
use nve_store::{NodeId, NodeStore, Rgba, TableSlot};
use skia_safe::Canvas;

/// Recording target handed to [`SkiaTableSystem::paint`]: a native Skia canvas in node-local
/// logical coordinates `(0..width, 0..height)`, already clipped to the node bounds.
///
/// The renderer records everything drawn here into a picture and replays it at any backing scale,
/// so plugins draw resolution-independent content in logical units and never see device pixels
/// or the backing scale factor.
pub struct PluginCanvas<'a> {
    canvas: &'a Canvas,
    width: f32,
    height: f32,
    inherited_text_color: Rgba,
    isolated: Cell<bool>,
    has_content: Cell<bool>,
}

impl<'a> PluginCanvas<'a> {
    /// Wraps `canvas` for a `width x height` node whose resolved `currentColor` is
    /// `inherited_text_color`.
    #[inline]
    pub fn new(canvas: &'a Canvas, width: f32, height: f32, inherited_text_color: Rgba) -> Self {
        Self {
            canvas,
            width,
            height,
            inherited_text_color,
            isolated: Cell::new(false),
            has_content: Cell::new(false),
        }
    }

    #[inline]
    pub fn canvas(&self) -> &'a Canvas {
        self.canvas
    }

    #[inline]
    pub fn width(&self) -> f32 {
        self.width
    }

    #[inline]
    pub fn height(&self) -> f32 {
        self.height
    }

    #[inline]
    pub fn inherited_text_color(&self) -> Rgba {
        self.inherited_text_color
    }

    /// Requests that the recorded drawing composite through its own transparent layer, so
    /// `BlendMode::Clear` / `BlendMode::Src` replace only the plugin's own pixels instead of the
    /// backdrop underneath the node. Plugins call it before drawing with such a blend mode.
    #[inline]
    pub fn isolate(&self) {
        self.isolated.set(true);
    }

    #[inline]
    pub fn is_isolated(&self) -> bool {
        self.isolated.get()
    }

    /// Whether an earlier plugin on this node already painted onto this canvas: a `Clear` /
    /// `Src` blend then needs [`Self::isolate`] even before the current plugin drew anything.
    #[inline]
    pub fn has_content(&self) -> bool {
        self.has_content.get()
    }
}

/// Uniform capability plugin trait: plugins draw natively through the Skia API.
pub trait SkiaTableSystem: Send + Sync + 'static {
    /// Table slot handled by this plugin (e.g. `Svg::slot()`, `Canvas::slot()`).
    fn slot(&self) -> TableSlot;

    /// Draws `node` onto `target` in node-local logical coordinates. Returns `false` when it
    /// drew nothing (e.g. the node row or its resource is missing).
    ///
    /// The output is recorded into a cached picture: it must depend only on the store state
    /// behind the node's plugin epoch, the node size and `target.inherited_text_color()`, and it
    /// must draw only raster or lazy images (no GPU texture-backed images: pictures outlive GPU
    /// contexts).
    fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool;

    /// Whether [`Self::paint`] composites only like `SrcOver` (or calls
    /// [`PluginCanvas::isolate`] itself before a `Clear` / `Src` blend). The default `false`
    /// composites the plugin's picture through its own layer, so a `canvas.clear(..)` never
    /// punches through the backdrop; plugins that guarantee `SrcOver` skip that layer.
    fn composites_src_over(&self) -> bool {
        false
    }

    /// Handles a typed imperative command addressed to this table on `node`.
    fn handle_command(
        &self,
        _store: &NodeStore,
        _node: NodeId,
        _op: u32,
        _payload: &[u8],
        _events: &mut EventBatchBuf,
    ) {
    }

    /// Cleans up per-node plugin state when `node` detaches this table or is removed.
    fn remove_node(&self, _node: NodeId) {}

    /// Clears all per-node plugin state when the owning backend is reset.
    fn reset(&self) {}

    /// Releases cached plugin memory in response to OS memory pressure.
    fn trim_memory(&self, _level: crate::gpu::MemoryPressureLevel) {}
}

/// Registry of [`SkiaTableSystem`] plugins installed on a Skia renderer.
pub struct SkiaTableRegistry {
    systems: Vec<Arc<dyn SkiaTableSystem>>,
    generation: u64,
}

impl Default for SkiaTableRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl SkiaTableRegistry {
    pub fn new() -> Self {
        Self {
            systems: Vec::new(),
            generation: crate::next_plugin_epoch(),
        }
    }

    pub fn register<S: SkiaTableSystem>(&mut self, system: S) -> &mut Self {
        let slot = system.slot();
        self.systems.retain(|s| s.slot() != slot);
        self.systems.push(Arc::new(system));
        self.generation = crate::next_plugin_epoch();
        self
    }

    /// Process-wide monotonic generation bumped on registry construction and every
    /// [`Self::register`] call so recorded plugin pictures re-record after registry changes.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[inline]
    pub fn get(&self, slot: TableSlot) -> Option<&Arc<dyn SkiaTableSystem>> {
        self.systems.iter().find(|s| s.slot() == slot)
    }

    #[inline]
    pub fn iter(&self) -> &[Arc<dyn SkiaTableSystem>] {
        &self.systems
    }

    /// Draws every registered plugin whose table is attached to `node` onto `target`, in
    /// registration order. Returns `true` when any of them drew.
    pub fn paint(&self, store: &NodeStore, node: NodeId, target: &PluginCanvas<'_>) -> bool {
        let mut painted = false;
        for sys in &self.systems {
            if store.has_slot(node, sys.slot()) {
                if !sys.composites_src_over() {
                    target.isolate();
                }
                if sys.paint(store, node, target) {
                    painted = true;
                    target.has_content.set(true);
                }
            }
        }
        painted
    }

    /// Dispatches a typed command to the registered plugin for `slot`.
    pub fn dispatch_command(
        &self,
        store: &NodeStore,
        node: NodeId,
        slot: TableSlot,
        op: u32,
        payload: &[u8],
        events: &mut EventBatchBuf,
    ) -> bool {
        if let Some(sys) = self.get(slot) {
            sys.handle_command(store, node, op, payload, events);
            true
        } else {
            false
        }
    }

    /// Notifies every registered plugin that `node` has been removed from the store.
    pub fn remove_node(&self, node: NodeId) {
        for sys in &self.systems {
            sys.remove_node(node);
        }
    }

    /// Notifies every registered plugin that the owning backend has been reset.
    pub fn reset(&self) {
        for sys in &self.systems {
            sys.reset();
        }
    }

    /// Notifies every registered plugin to trim cached memory for `level`.
    pub fn trim_memory(&self, level: crate::gpu::MemoryPressureLevel) {
        for sys in &self.systems {
            sys.trim_memory(level);
        }
    }
}

/// Test plugins: fills `(x, y, w, h)` (node-local logical units) with `color`.
#[cfg(test)]
pub(crate) fn fill_test_rect(
    target: &PluginCanvas<'_>,
    (x, y, w, h): (f32, f32, f32, f32),
    color: nve_abi::ColorRgba,
) {
    let skia_color = skia_safe::Color::from_argb(color.a, color.r, color.g, color.b);
    let paint = skia_safe::Paint::new(skia_safe::Color4f::from(skia_color), None);
    target.canvas().draw_rect(skia_safe::Rect::from_xywh(x, y, w, h), &paint);
}
