//! Uniform plugin system (`SkiaTableSystem` + `SkiaTableRegistry`) for `nve-backend-skia`.
//!
//! `nve-backend-skia` has **zero dependencies** on any capability module (`svg`, `canvas`, or 3P
//! plugins). Thin leaf crates (`nve-svg-skia`, `nve-canvas-skia`, 3P crates) implement
//! [`SkiaTableSystem`] and register onto a [`SkiaTableRegistry`].
//!
//! Plugins draw only through the Skia API ([INV:plugins-native-skia]): the renderer hands each
//! plugin a [`PluginCanvas`] whose drawing it records into a `skia_safe::Picture`, caches per node
//! and replays every frame. There is no plugin pixel buffer and no CPU-to-texture upload.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use nve_abi::ColorRgba;
use nve_engine::LayoutRect;
pub use nve_resources::external_frame::ExternalMirrorMode;
use nve_resources::external_frame::{
    ExternalFrameRegistry, ExternalFrameSource, ExternalSourceHandle, ExternalTextureId,
};
use nve_store::lru::{FastBuildHasher, SlabLru};
use nve_store::{NodeId, NodeStore, Rgba, TableSlot};
use nve_tables::tables::{ImageFit, ImageSampling};
use skia_safe::{Canvas, Color, FontMgr, Paint, PaintStyle, Path, Picture};

use crate::gpu::skia_primitives::draw_bitmap_text_skia;
use crate::gpu::text_blob::{build_transient_text_blob, BaseTypefaceEntry};
use crate::text::{CosmicTextEngine, SkiaShapedRuns, TextAlign};

/// Declarative live external-texture binding returned by [`SkiaTableSystem::external_texture`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExternalTextureBinding {
    pub texture_id: ExternalTextureId,
    pub fit: ImageFit,
    pub sampling: ImageSampling,
    pub mirror: ExternalMirrorMode,
    /// Explicit clockwise quarter-turn override (`0..=3`), or `None` to follow `frame.rotation_deg`.
    pub quarter_turns: Option<u8>,
}

const _: () = assert!(std::mem::size_of::<ExternalTextureBinding>() == 16);

/// Text styling parameters for [`PluginCanvas::measure_text`] and [`PluginCanvas::draw_text`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PluginTextStyle { pub font_size: f32, pub font_weight: u16, pub color: Rgba, pub monospace: bool }

impl Default for PluginTextStyle {
    #[inline]
    fn default() -> Self { Self { font_size: 12.0, font_weight: 400, color: Rgba::BLACK, monospace: false } }
}

pub(crate) trait PluginTextDriver {
    fn measure_text(&self, text: &str, style: PluginTextStyle) -> (f32, f32);
    fn draw_text(&self, canvas: &Canvas, text: &str, x: f32, y: f32, style: PluginTextStyle);
}

pub(crate) struct PluginTextCtx<'a> {
    pub(crate) font_mgr: &'a FontMgr,
    pub(crate) text_engine: &'a CosmicTextEngine,
    pub(crate) base_typefaces: &'a mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    pub(crate) shaped_scratch: &'a mut SkiaShapedRuns,
    pub(crate) typeface_hits: &'a mut u64,
    pub(crate) typeface_misses: &'a mut u64,
}

impl PluginTextDriver for RefCell<PluginTextCtx<'_>> {
    fn measure_text(&self, text: &str, s: PluginTextStyle) -> (f32, f32) {
        self.borrow().text_engine.measure_text_styled(text, s.font_size, s.font_weight, s.monospace, None)
    }

    fn draw_text(&self, canvas: &Canvas, text: &str, x: f32, y: f32, s: PluginTextStyle) {
        let mut c = self.borrow_mut();
        let (fm, eng) = (c.font_mgr, c.text_engine);
        let r = &mut *c;
        draw_shaped_or_bitmap(canvas, fm, eng, r.base_typefaces, r.shaped_scratch, r.typeface_hits, r.typeface_misses, text, x, y, s);
    }
}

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
    path_bytes: Cell<usize>,
    text_driver: Option<&'a (dyn PluginTextDriver + 'a)>,
}

/// Heap bytes a recorded `picture` keeps alive, given the `path_bytes` of the paths drawn into
/// it: Skia's `Picture::approximate_bytes_used` counts a recorded path as its fixed-size handle
/// only (a 100k-point polyline weighs a few hundred bytes), so byte-budgeted picture caches add
/// the paths' point and verb storage themselves.
#[inline]
pub fn retained_picture_bytes(picture: &Picture, path_bytes: usize) -> usize {
    picture
        .approximate_bytes_used()
        .saturating_add(path_bytes)
        .max(64)
}

impl<'a> PluginCanvas<'a> {
    /// Wraps `canvas` for a `width x height` node whose resolved `currentColor` is
    /// `inherited_text_color`.
    #[inline]
    pub fn new(canvas: &'a Canvas, width: f32, height: f32, inherited_text_color: Rgba) -> Self {
        Self::with_text_driver(canvas, width, height, inherited_text_color, None)
    }

    #[inline]
    pub(crate) fn with_text_driver(
        canvas: &'a Canvas, width: f32, height: f32, inherited_text_color: Rgba,
        text_driver: Option<&'a (dyn PluginTextDriver + 'a)>,
    ) -> Self {
        Self { canvas, width, height, inherited_text_color, isolated: Cell::new(false), path_bytes: Cell::new(0), text_driver }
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

    /// Composites everything this plugin draws on this node (also what it drew before the call)
    /// through its own transparent layer, so `BlendMode::Clear` / `BlendMode::Src` replace only
    /// this plugin's pixels, never the backdrop or another plugin on the same node. Plugins call
    /// it when they draw with such a blend mode.
    #[inline]
    pub fn isolate(&self) {
        self.isolated.set(true);
    }

    #[inline]
    pub fn is_isolated(&self) -> bool {
        self.isolated.get()
    }

    /// Draws `path` and charges its point and verb storage to the node's cached picture (see
    /// [`retained_picture_bytes`]). Plugins draw paths through it rather than the raw
    /// [`Self::canvas`] so the picture cache's byte budget bounds their real memory.
    #[inline]
    pub fn draw_path(&self, path: &Path, paint: &Paint) {
        self.canvas.draw_path(path, paint);
        self.path_bytes
            .set(self.path_bytes.get().saturating_add(path.approximate_bytes_used()));
    }

    /// Path bytes charged through [`Self::draw_path`].
    #[inline]
    pub fn path_bytes(&self) -> usize {
        self.path_bytes.get()
    }

    /// Measures `text` in logical pixels using the renderer's `CosmicTextEngine`.
    pub fn measure_text(&self, text: &str, s: PluginTextStyle) -> (f32, f32) {
        if text.is_empty() { return (0.0, 0.0); }
        match self.text_driver {
            Some(d) => d.measure_text(text, s),
            None => CosmicTextEngine::shared().measure_text_styled(text, s.font_size, s.font_weight, s.monospace, None),
        }
    }

    /// Draws `text` at top-left `(x, y)` via `CosmicTextEngine` + `FontMgr` `TextBlob` with bitmap fallback.
    pub fn draw_text(&self, text: &str, x: f32, y: f32, s: PluginTextStyle) {
        if text.is_empty() || s.color.a() == 0 || !x.is_finite() || !y.is_finite() { return; }
        if let Some(d) = self.text_driver { d.draw_text(self.canvas, text, x, y, s); return; }
        let eng = CosmicTextEngine::shared();
        thread_local! {
            static FB: RefCell<(FontMgr, SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>, SkiaShapedRuns)> =
                RefCell::new((FontMgr::new(), SlabLru::with_initial_capacity_and_hasher(32, 4 * 1024 * 1024, 8, FastBuildHasher), SkiaShapedRuns::default()));
        }
        FB.with(|cell| {
            let mut g = cell.borrow_mut();
            let (fm, tf, sc) = &mut *g;
            let (mut h, mut m) = (0u64, 0u64);
            draw_shaped_or_bitmap(self.canvas, fm, &eng, tf, sc, &mut h, &mut m, text, x, y, s);
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_shaped_or_bitmap(
    canvas: &Canvas, fm: &FontMgr, eng: &CosmicTextEngine,
    tf: &mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    sc: &mut SkiaShapedRuns, hits: &mut u64, misses: &mut u64, text: &str, x: f32, y: f32, s: PluginTextStyle,
) {
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_style(PaintStyle::Fill).set_color(Color::from_argb(s.color.a(), s.color.r(), s.color.g(), s.color.b()));
    if eng.has_system_fonts()
        && let Some(blob) = build_transient_text_blob(fm, eng, tf, sc, text, s.font_size, s.font_weight, s.monospace, TextAlign::Left, None, 0.0, hits, misses)
    {
        canvas.draw_text_blob(&blob, (x, y), &paint);
    } else {
        let (tw, th) = eng.measure_text_styled(text, s.font_size, s.font_weight, s.monospace, None);
        draw_bitmap_text_skia(canvas, &mut paint, LayoutRect { x, y, width: tw.max(1.0), height: th.max(1.0) }, text, s.font_size, s.font_weight, TextAlign::Left, ColorRgba::from(s.color));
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

    /// Returns `true` when this plugin supplies live external textures via
    /// [`Self::external_texture`]. Static Skia plugins leave the default `false` so
    /// [`SkiaTableRegistry`] takes a single predicted branch straight to `PluginPictureCache`.
    fn is_external_texture_system(&self) -> bool {
        false
    }

    /// Returns a live external-texture binding for `node` (bypassing `PluginPictureCache`).
    ///
    /// Systems overriding this MUST also return `true` from [`Self::is_external_texture_system`].
    /// Static Skia plugins leave the default `None`.
    fn external_texture(&self, _store: &NodeStore, _node: NodeId) -> Option<ExternalTextureBinding> {
        None
    }

    /// Whether [`Self::paint`] composites only like `SrcOver` (or calls
    /// [`PluginCanvas::isolate`] itself before a `Clear` / `Src` blend). The default `false`
    /// composites the plugin's picture through its own layer, so a `canvas.clear(..)` never
    /// punches through the backdrop; plugins that guarantee `SrcOver` skip that layer.
    fn composites_src_over(&self) -> bool {
        false
    }

    /// Returns `true` when changes to another table `slot` (including attach/detach) must
    /// invalidate cached pictures for nodes carrying this plugin's table.
    fn watches_slot(&self, _slot: TableSlot) -> bool { false }

    /// Returns `true` when changes to a node's child list (`ChangeSet::children`) must invalidate
    /// cached pictures for nodes carrying this plugin's table.
    fn invalidates_on_children(&self) -> bool { false }

    /// Returns `true` when [`Self::paint`] depends on live wall-clock time for `node` and must
    /// bypass `PluginPictureCache` so every frame paints fresh output without caching stale state.
    fn is_time_varying(&self, _store: &NodeStore, _node: NodeId) -> bool { false }
    /// Cleans up per-node plugin state when `node` detaches this table or is removed.
    fn remove_node(&self, _node: NodeId) {}

    /// Clears all per-node plugin state when the owning backend is reset.
    fn reset(&self) {}

    /// Releases cached plugin memory in response to OS memory pressure.
    fn trim_memory(&self, _level: crate::gpu::MemoryPressureLevel) {}
}

/// Most removed nodes a [`RemovedNodeLog`] keeps; a presenter that falls further behind clears its
/// plugin pictures instead of forgetting them one by one.
pub(crate) const REMOVED_NODE_LOG_CAP: usize = 4096;

/// Position of a presenter in a [`RemovedNodeLog`]: which log (a registry and backend reset start a
/// new one) and how many removals it has already applied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct RemovedNodeCursor {
    log: u64,
    seq: u64,
}

/// Bounded log of nodes removed from the store, so every presenter-owned plugin picture cache
/// drops the pictures of removed nodes on its next frame instead of keeping them until LRU
/// eviction or slot reuse.
#[derive(Debug)]
pub(crate) struct RemovedNodeLog {
    id: u64,
    /// Sequence number of `nodes[0]`.
    start: u64,
    nodes: Vec<NodeId>,
}

impl RemovedNodeLog {
    fn new() -> Self {
        Self {
            id: crate::next_plugin_epoch(),
            start: 0,
            nodes: Vec::new(),
        }
    }

    fn push(&mut self, node: NodeId) {
        if self.nodes.len() == REMOVED_NODE_LOG_CAP {
            let dropped = REMOVED_NODE_LOG_CAP / 2;
            self.nodes.drain(..dropped);
            self.start += dropped as u64;
        }
        self.nodes.push(node);
    }

    /// The cursor after every logged removal.
    #[inline]
    pub(crate) fn end(&self) -> RemovedNodeCursor {
        RemovedNodeCursor {
            log: self.id,
            seq: self.start + self.nodes.len() as u64,
        }
    }

    /// Nodes removed after `cursor`, or `None` when `cursor` belongs to another log or the log
    /// already dropped part of the range (the caller must then forget everything).
    #[inline]
    pub(crate) fn since(&self, cursor: RemovedNodeCursor) -> Option<&[NodeId]> {
        if cursor.log != self.id || cursor.seq < self.start {
            return None;
        }
        self.nodes.get((cursor.seq - self.start) as usize..)
    }
}

/// Registry of [`SkiaTableSystem`] plugins installed on a Skia renderer.
pub struct SkiaTableRegistry {
    systems: Vec<Arc<dyn SkiaTableSystem>>,
    external_frames: Arc<ExternalFrameRegistry>,
    has_external_texture_systems: bool,
    generation: u64,
    removed: RemovedNodeLog,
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
            external_frames: Arc::new(ExternalFrameRegistry::new()),
            has_external_texture_systems: false,
            generation: crate::next_plugin_epoch(),
            removed: RemovedNodeLog::new(),
        }
    }

    /// Returns the [`ExternalFrameRegistry`] consulted for [`ExternalTextureBinding`] nodes.
    #[inline]
    pub fn external_frames(&self) -> &Arc<ExternalFrameRegistry> {
        &self.external_frames
    }

    /// Replaces this registry's [`ExternalFrameRegistry`] with a shared host registry.
    pub fn set_external_frames(&mut self, registry: Arc<ExternalFrameRegistry>) -> &mut Self {
        self.external_frames = registry;
        self
    }

    /// Registers an [`ExternalFrameSource`] onto this registry's [`ExternalFrameRegistry`].
    pub fn register_external_frame_source(
        &self,
        source: Arc<dyn ExternalFrameSource>,
    ) -> ExternalSourceHandle {
        self.external_frames.register(source)
    }

    pub fn register<S: SkiaTableSystem>(&mut self, system: S) -> &mut Self {
        let slot = system.slot();
        self.systems.retain(|s| s.slot() != slot);
        self.systems.push(Arc::new(system));
        self.has_external_texture_systems = self
            .systems
            .iter()
            .any(|s| s.is_external_texture_system());
        self.generation = crate::next_plugin_epoch();
        self
    }

    /// Returns `true` when at least one registered plugin supplies live external textures.
    #[inline]
    pub fn has_external_texture_systems(&self) -> bool {
        self.has_external_texture_systems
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

    /// The registered plugins whose table is attached to `node`, in registration (paint) order.
    #[inline]
    pub fn attached<'s>(
        &'s self,
        store: &'s NodeStore,
        node: NodeId,
    ) -> impl Iterator<Item = &'s Arc<dyn SkiaTableSystem>> + 's {
        self.systems
            .iter()
            .filter(move |sys| store.has_slot(node, sys.slot()))
    }

    /// Notifies every registered plugin that `node` has been removed from the store and logs it
    /// for the presenters' plugin picture caches.
    pub fn remove_node(&mut self, node: NodeId) {
        for sys in &self.systems {
            sys.remove_node(node);
        }
        self.removed.push(node);
    }

    /// Nodes removed from the store, drained by each presenter's plugin picture cache.
    #[inline]
    pub(crate) fn removed_nodes(&self) -> &RemovedNodeLog {
        &self.removed
    }

    /// Notifies every registered plugin that the owning backend has been reset; presenters drop
    /// every plugin picture on their next frame.
    pub fn reset(&mut self) {
        for sys in &self.systems {
            sys.reset();
        }
        self.removed = RemovedNodeLog::new();
    }

    /// Notifies every registered plugin to trim cached memory for `level`.
    pub fn trim_memory(&self, level: crate::gpu::MemoryPressureLevel) {
        for sys in &self.systems {
            sys.trim_memory(level);
        }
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
    pub hud_banner: Option<&'a str>,
    pub layers: &'a [&'a dyn PaintLayer],
}

impl<'a> FramePaintLayers<'a> {
    #[inline]
    pub const fn new(hud_banner: Option<&'a str>, layers: &'a [&'a dyn PaintLayer]) -> Self {
        Self { hud_banner, layers }
    }

    #[inline]
    pub const fn hud(hud_banner: Option<&'a str>) -> Self {
        Self { hud_banner, layers: &[] }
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
