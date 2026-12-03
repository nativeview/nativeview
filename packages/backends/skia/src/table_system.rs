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
use nve_store::{NodeId, NodeStore, Rgba, TableSet, TableSlot};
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

/// Paint phase within a node's local op sequence where a [`SkiaTableSystem`] draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SkiaPaintPhase {
    /// Paints after backgrounds/images and strictly behind inset shadows, borders, and children.
    BeforeBorders,
    /// Paints in CSS Appendix E Step 7 foreground order (after borders and text).
    #[default]
    Foreground,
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

    /// Paint phase for this plugin (`BeforeBorders` vs `Foreground`). Defaults to `Foreground`.
    fn paint_phase(&self) -> SkiaPaintPhase {
        SkiaPaintPhase::Foreground
    }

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

    /// Declarative bitset of other table slots whose changes (including attach/detach) must
    /// invalidate cached pictures for nodes carrying this plugin's table.
    ///
    /// [`SkiaTableRegistry::register`] unions this bitset with [`Self::watches_slot`] probes so
    /// existing plugins implementing either hook populate `watches_slot_masks` identically.
    fn watched_slots(&self) -> TableSet {
        TableSet::EMPTY
    }

    /// Returns `true` when changes to another table `slot` (including attach/detach) must
    /// invalidate cached pictures for nodes carrying this plugin's table.
    fn watches_slot(&self, _slot: TableSlot) -> bool { false }

    /// Returns `true` when changes to a node's child list (`ChangeSet::children`) must invalidate
    /// cached pictures for nodes carrying this plugin's table.
    fn invalidates_on_children(&self) -> bool { false }

    /// System-level prefilter indicating [`Self::is_time_varying`] may return `true` for some
    /// nodes. Static plugins leave this `false` so warm `PluginPictureCache` hits pay a single
    /// bitmask test with zero vtable calls.
    fn may_be_time_varying(&self) -> bool { false }

    /// Returns `true` when [`Self::paint`] depends on live wall-clock time for `node` and must
    /// bypass `PluginPictureCache` so every frame paints fresh output without caching stale state.
    ///
    /// Systems overriding this MUST also return `true` from [`Self::may_be_time_varying`].
    fn is_time_varying(&self, _store: &NodeStore, _node: NodeId) -> bool { false }

    /// Table-major commit preparation hook invoked once per commit when this plugin's table has
    /// dirty (`dirty`) or `detached` owners in `ChangeSet`.
    fn prepare_batch(&self, _store: &NodeStore, _dirty: &[NodeId], _detached: &[NodeId]) {}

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

/// Zero-allocation iterator over registered [`SkiaTableSystem`]s in registration (paint) order.
pub struct SkiaTableSystemsIter<'a> {
    slots: &'a [Option<Arc<dyn SkiaTableSystem>>; 128],
    order: std::slice::Iter<'a, TableSlot>,
}
impl SkiaTableSystemsIter<'_> {
    #[inline] pub fn is_empty(&self) -> bool { self.order.len() == 0 }
}
impl<'a> Iterator for SkiaTableSystemsIter<'a> {
    type Item = &'a Arc<dyn SkiaTableSystem>;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.order.find_map(|s| self.slots[usize::from(s.0)].as_ref())
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) { self.order.size_hint() }
}
impl ExactSizeIterator for SkiaTableSystemsIter<'_> {}

/// Zero-allocation iterator over plugins matching a `u128` mask in registration paint order.
pub struct SkiaMaskedSystemsIter<'a> { registry: &'a SkiaTableRegistry, remaining: u128, order_idx: usize }
impl<'a> Iterator for SkiaMaskedSystemsIter<'a> {
    type Item = &'a Arc<dyn SkiaTableSystem>;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 { return None; }
        if self.remaining.is_power_of_two() {
            let idx = self.remaining.trailing_zeros() as usize;
            self.remaining = 0;
            return self.registry.slots[idx].as_ref();
        }
        while self.order_idx < usize::from(self.registry.order_len) {
            let slot = self.registry.order[self.order_idx];
            self.order_idx += 1;
            let bit = slot.bit();
            if (self.remaining & bit) != 0 {
                self.remaining &= !bit;
                if let Some(sys) = self.registry.slots[usize::from(slot.0)].as_ref() { return Some(sys); }
            }
        }
        self.remaining = 0;
        None
    }
}

/// Slot-indexed registry of [`SkiaTableSystem`] plugins (`[INV:zero-overhead-component-dispatch]`).
pub struct SkiaTableRegistry {
    slots: [Option<Arc<dyn SkiaTableSystem>>; 128],
    order: [TableSlot; 128],
    order_len: u8,
    registered: u128,
    may_be_time_varying: u128,
    external_texture: u128,
    before_borders: u128,
    invalidates_on_children: u128,
    watches_slot_masks: [u128; 128],
    external_frames: Arc<ExternalFrameRegistry>,
    generation: u64,
    removed: RemovedNodeLog,
}

impl Default for SkiaTableRegistry {
    fn default() -> Self { Self::new() }
}

impl SkiaTableRegistry {
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| None),
            order: [TableSlot(0); 128],
            order_len: 0,
            registered: 0,
            may_be_time_varying: 0,
            external_texture: 0,
            before_borders: 0,
            invalidates_on_children: 0,
            watches_slot_masks: [0; 128],
            external_frames: Arc::new(ExternalFrameRegistry::new()),
            generation: crate::next_plugin_epoch(),
            removed: RemovedNodeLog::new(),
        }
    }

    #[inline] pub fn external_frames(&self) -> &Arc<ExternalFrameRegistry> { &self.external_frames }
    pub fn set_external_frames(&mut self, registry: Arc<ExternalFrameRegistry>) -> &mut Self { self.external_frames = registry; self }
    pub fn register_external_frame_source(&self, source: Arc<dyn ExternalFrameSource>) -> ExternalSourceHandle { self.external_frames.register(source) }

    pub fn register<S: SkiaTableSystem>(&mut self, system: S) -> &mut Self {
        let slot = system.slot();
        let bit = slot.bit();
        if (self.registered & bit) != 0 {
            let len = usize::from(self.order_len);
            if let Some(pos) = self.order[..len].iter().position(|&s| s == slot) {
                self.order.copy_within(pos + 1..len, pos);
                self.order_len -= 1;
            }
            for mask in &mut self.watches_slot_masks { *mask &= !bit; }
            self.may_be_time_varying &= !bit;
            self.external_texture &= !bit;
            self.before_borders &= !bit;
            self.invalidates_on_children &= !bit;
        }
        let mut watched = system.watched_slots().raw();
        for s in 0u8..128 {
            if system.watches_slot(TableSlot(s)) { watched |= TableSlot(s).bit(); }
        }
        for w in TableSet(watched & !bit).iter_slots() {
            self.watches_slot_masks[usize::from(w.0)] |= bit;
        }
        self.registered |= bit;
        if system.may_be_time_varying() { self.may_be_time_varying |= bit; }
        if system.is_external_texture_system() { self.external_texture |= bit; }
        if system.paint_phase() == SkiaPaintPhase::BeforeBorders { self.before_borders |= bit; }
        if system.invalidates_on_children() { self.invalidates_on_children |= bit; }
        self.slots[usize::from(slot.0)] = Some(Arc::new(system));
        let pos = usize::from(self.order_len);
        self.order[pos] = slot;
        self.order_len += 1;
        self.generation = crate::next_plugin_epoch();
        self
    }

    #[inline] pub fn is_empty(&self) -> bool { self.registered == 0 }
    #[inline] pub fn len(&self) -> usize { usize::from(self.order_len) }
    #[inline] pub fn registered_mask(&self) -> u128 { self.registered }
    #[inline] pub fn may_be_time_varying_mask(&self) -> u128 { self.may_be_time_varying }
    #[inline] pub fn external_texture_mask(&self) -> u128 { self.external_texture }
    #[inline] pub fn before_borders_mask(&self) -> u128 { self.before_borders }
    #[inline] pub fn foreground_mask(&self) -> u128 { self.registered & !self.before_borders }
    #[inline] pub fn invalidates_on_children_mask(&self) -> u128 { self.invalidates_on_children }
    #[inline] pub fn watchers_of(&self, slot: TableSlot) -> u128 { self.watches_slot_masks[usize::from(slot.0)] }
    #[inline] pub fn order_slots(&self) -> &[TableSlot] { &self.order[..usize::from(self.order_len)] }
    #[inline] pub fn has_external_texture_systems(&self) -> bool { self.external_texture != 0 }
    #[inline] pub fn generation(&self) -> u64 { self.generation }
    #[inline] pub fn get(&self, slot: TableSlot) -> Option<&Arc<dyn SkiaTableSystem>> { self.slots[usize::from(slot.0)].as_ref() }
    #[inline] pub fn iter(&self) -> SkiaTableSystemsIter<'_> {
        SkiaTableSystemsIter { slots: &self.slots, order: self.order_slots().iter() }
    }
    #[inline] pub fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 { if self.registered == 0 { 0 } else { store.node_tables(node).raw() & self.registered } }

    #[inline]
    pub fn active_phase_mask(&self, store: &NodeStore, node: NodeId, phase: SkiaPaintPhase) -> u128 {
        let bits = match phase { SkiaPaintPhase::BeforeBorders => self.before_borders, SkiaPaintPhase::Foreground => self.foreground_mask() };
        if bits == 0 { 0 } else { store.node_tables(node).raw() & bits }
    }
    #[inline] pub fn has_any_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_mask(store, node) != 0 }
    #[inline] pub fn has_foreground_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_phase_mask(store, node, SkiaPaintPhase::Foreground) != 0 }
    #[inline] pub fn has_before_borders_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_phase_mask(store, node, SkiaPaintPhase::BeforeBorders) != 0 }

    /// Invokes `f` for each plugin in `mask` in registration order (0/1-bit fast path).
    #[inline]
    pub fn for_each_in_mask(&self, mask: u128, mut f: impl FnMut(&Arc<dyn SkiaTableSystem>)) {
        let _ = self.any_in_mask(mask, |sys| { f(sys); false });
    }

    /// Returns `true` if `f` returns `true` for any plugin in `mask` (0/1-bit fast path).
    #[inline]
    pub fn any_in_mask(&self, mask: u128, mut f: impl FnMut(&Arc<dyn SkiaTableSystem>) -> bool) -> bool {
        if mask == 0 { return false; }
        if mask.is_power_of_two() {
            return self.slots[mask.trailing_zeros() as usize].as_ref().is_some_and(f);
        }
        let mut rem = mask;
        for &slot in self.order_slots() {
            let bit = slot.bit();
            if (rem & bit) != 0 {
                if self.slots[usize::from(slot.0)].as_ref().is_some_and(&mut f) { return true; }
                rem &= !bit;
                if rem == 0 { break; }
            }
        }
        false
    }

    /// The registered plugins whose table is attached to `node`, in registration (paint) order.
    #[inline]
    pub fn attached<'s>(&'s self, store: &NodeStore, node: NodeId) -> SkiaMaskedSystemsIter<'s> {
        SkiaMaskedSystemsIter { registry: self, remaining: self.active_mask(store, node), order_idx: 0 }
    }

    pub fn remove_node(&mut self, node: NodeId) {
        for &slot in &self.order[..usize::from(self.order_len)] {
            if let Some(sys) = self.slots[usize::from(slot.0)].as_ref() { sys.remove_node(node); }
        }
        self.removed.push(node);
    }
    #[inline] pub(crate) fn removed_nodes(&self) -> &RemovedNodeLog { &self.removed }
    pub fn reset(&mut self) {
        for &slot in &self.order[..usize::from(self.order_len)] {
            if let Some(sys) = self.slots[usize::from(slot.0)].as_ref() { sys.reset(); }
        }
        self.removed = RemovedNodeLog::new();
    }
    pub fn trim_memory(&self, level: crate::gpu::MemoryPressureLevel) {
        for &slot in self.order_slots() {
            if let Some(sys) = self.slots[usize::from(slot.0)].as_ref() { sys.trim_memory(level); }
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
