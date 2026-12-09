//! Uniform plugin system (`SkiaTableSystem` + `SkiaTableRegistry`) for `nativeview-backend-skia`.
//!
//! `nativeview-backend-skia` has **zero dependencies** on any capability module (`svg`, `canvas`, or 3P
//! plugins). Thin leaf crates (`nativeview-svg-skia`, `nativeview-canvas-skia`, 3P crates) implement
//! [`SkiaTableSystem`] and register onto a [`SkiaTableRegistry`].
//!
//! Plugins draw only through the Skia API ([INV:plugins-native-skia]): the renderer hands each
//! plugin a [`PluginCanvas`] whose drawing it records into a `skia_safe::Picture`, caches per node
//! and replays every frame. There is no plugin pixel buffer and no CPU-to-texture upload.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_engine::ext::slot_registry::{MaskedSlotsIter, SlotRegistry, SlotRegistryIter};
use nativeview_engine::LayoutRect;
use nativeview_resources::external_frame::{
    ExternalFrameRegistry, ExternalFrameSource, ExternalSourceHandle,
};
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::{NodeId, NodeStore, Rgba, TableSet, TableSlot};
use skia_safe::{Canvas, Color, FontMgr, Paint, PaintStyle, Path, Picture};

pub use crate::gpu::plugin::direct::{
    DirectPaintCtx, DirectPaintGpu, DirectPluginCache, ExternalMirrorMode, ExternalTextureBinding,
    ExternalTextureQuery, TextureFilter, TextureRects,
};
pub use crate::gpu::plugin::layers::{
    FramePaintLayers, PaintLayer, RemovedNodeCursor, RemovedNodeLog,
};
use crate::gpu::skia_primitives::{draw_bitmap_text_skia, TextDrawParams};
use crate::gpu::text_blob::{
    build_transient_text_blob_with_family, BaseTypefaceEntry, TypefaceResolveCtx,
};
use crate::text_cache::TextLayoutParams;
use crate::text::{CosmicTextEngine, SkiaShapedRuns, TextAlign};

/// Text styling parameters for [`PluginCanvas::measure_text`] and [`PluginCanvas::draw_text`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PluginTextStyle {
    /// Logical font size in pixels.
    pub font_size: f32,
    /// CSS font weight (`100..=900`).
    pub font_weight: u16,
    /// Foreground RGBA text color.
    pub color: Rgba,
    /// When `true`, shapes with the monospace font family instead of sans-serif.
    pub monospace: bool,
}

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
        let mut ctx = TypefaceResolveCtx {
            font_mgr: fm,
            text_engine: eng,
            base_typefaces: r.base_typefaces,
            hits: r.typeface_hits,
            misses: r.typeface_misses,
        };
        draw_shaped_or_bitmap(
            canvas,
            &mut ctx,
            r.shaped_scratch,
            &StyledTextDraw::plain(text, x, y, s),
        );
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
    is_rtl: bool,
    is_dark_color_scheme: bool,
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
        Self::with_text_driver(canvas, width, height, inherited_text_color, false, false, None)
    }

    /// Configures whether the node's resolved layout direction is right-to-left.
    #[inline]
    pub fn with_rtl(mut self, is_rtl: bool) -> Self { self.is_rtl = is_rtl; self }

    /// Configures whether the node's resolved color scheme is dark (`Visual::color_scheme`).
    #[inline]
    pub fn with_dark_color_scheme(mut self, is_dark: bool) -> Self { self.is_dark_color_scheme = is_dark; self }

    #[inline]
    pub(crate) fn with_text_driver(
        canvas: &'a Canvas, width: f32, height: f32, inherited_text_color: Rgba, is_rtl: bool,
        is_dark_color_scheme: bool, text_driver: Option<&'a (dyn PluginTextDriver + 'a)>,
    ) -> Self {
        Self { canvas, width, height, inherited_text_color, is_rtl, is_dark_color_scheme, isolated: Cell::new(false), path_bytes: Cell::new(0), text_driver }
    }

    /// Underlying Skia [`Canvas`] in node-local logical coordinates.
    #[inline] pub fn canvas(&self) -> &'a Canvas { self.canvas }
    /// Node logical width in points/pixels.
    #[inline] pub fn width(&self) -> f32 { self.width }
    /// Node logical height in points/pixels.
    #[inline] pub fn height(&self) -> f32 { self.height }
    /// Resolved inherited text color (`currentColor`) for this node.
    #[inline] pub fn inherited_text_color(&self) -> Rgba { self.inherited_text_color }
    /// Resolved inherited layout direction of the node (`true` = RTL, `false` = LTR).
    #[inline] pub fn is_rtl(&self) -> bool { self.is_rtl }
    /// Resolved inherited color scheme of the node (`true` = dark, `false` = light).
    #[inline] pub fn is_dark_color_scheme(&self) -> bool { self.is_dark_color_scheme }

    /// Composites everything this plugin draws on this node (also what it drew before the call)
    /// through its own transparent layer, so `BlendMode::Clear` / `BlendMode::Src` replace only
    /// this plugin's pixels, never the backdrop or another plugin on the same node. Plugins call
    /// it when they draw with such a blend mode.
    #[inline]
    pub fn isolate(&self) {
        self.isolated.set(true);
    }

    /// Returns `true` if [`Self::isolate`] was requested while recording this plugin.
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
            let mut ctx = TypefaceResolveCtx {
                font_mgr: fm,
                text_engine: &eng,
                base_typefaces: tf,
                hits: &mut h,
                misses: &mut m,
            };
            draw_shaped_or_bitmap(
                self.canvas,
                &mut ctx,
                sc,
                &StyledTextDraw::plain(text, x, y, s),
            );
        });
    }
}

/// Text placement, style, optional CSS font family, and optional wrap width for
/// [`draw_shaped_or_bitmap`].
#[derive(Clone, Copy)]
pub(crate) struct StyledTextDraw<'a> {
    pub(crate) text: &'a str,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) style: PluginTextStyle,
    pub(crate) font_family: &'a str,
    pub(crate) wrap_width: Option<f32>,
}

impl<'a> StyledTextDraw<'a> {
    #[inline]
    pub(crate) const fn plain(text: &'a str, x: f32, y: f32, style: PluginTextStyle) -> Self {
        Self {
            text,
            x,
            y,
            style,
            font_family: "",
            wrap_width: None,
        }
    }
}

pub(crate) fn draw_shaped_or_bitmap(
    canvas: &Canvas,
    ctx: &mut TypefaceResolveCtx<'_>,
    sc: &mut SkiaShapedRuns,
    draw: &StyledTextDraw<'_>,
) {
    let s = draw.style;
    let mut paint = Paint::default();
    paint.set_anti_alias(true).set_style(PaintStyle::Fill).set_color(Color::from_argb(s.color.a(), s.color.r(), s.color.g(), s.color.b()));
    let params = TextLayoutParams::new(s.font_size, s.font_weight, TextAlign::Left, draw.wrap_width, 0.0)
        .with_monospace(s.monospace);
    if ctx.text_engine.has_system_fonts()
        && let Some(blob) = build_transient_text_blob_with_family(ctx, sc, draw.text, params, draw.font_family)
    {
        sc.clear();
        canvas.draw_text_blob(&blob, (draw.x, draw.y), &paint);
    } else {
        sc.clear();
        let (tw, th) = ctx.text_engine.measure_text_uncached(draw.text, s.font_size, s.font_weight, draw.wrap_width);
        let box_w = draw.wrap_width.unwrap_or(tw).max(1.0);
        draw_bitmap_text_skia(
            canvas,
            &mut paint,
            &TextDrawParams {
                rect: LayoutRect { x: draw.x, y: draw.y, width: box_w, height: th.max(1.0) },
                text: draw.text,
                font_size: s.font_size,
                font_weight: s.font_weight,
                text_align: TextAlign::Left,
                color: ColorRgba::from(s.color),
            },
        );
    }
}

/// Paint phase within a node's local op sequence where a [`SkiaTableSystem`] draws.
pub use nativeview_compositor::PluginPaintPhase as SkiaPaintPhase;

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

    /// Paint phase for this plugin (`BeforeBackground`, `BeforeBorders`, or `Foreground`).
    /// Defaults to `Foreground`.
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
    /// Plugins call `query.acquire_oriented_size(texture_id, quarter_turns)` to obtain the live
    /// oriented frame dimensions `(eff_w, eff_h)` and compute `rects` against `rect`.
    ///
    /// Systems overriding this MUST also return `true` from [`Self::is_external_texture_system`].
    /// Static Skia plugins leave the default `None`.
    fn external_texture(
        &self,
        _store: &NodeStore,
        _node: NodeId,
        _rect: LayoutRect,
        _query: &mut ExternalTextureQuery<'_>,
    ) -> Option<ExternalTextureBinding> {
        None
    }

    /// Returns `true` when this plugin draws directly onto the live Skia [`Canvas`] via
    /// [`Self::draw_direct`] (bypassing `PluginPictureCache`).
    fn paints_directly(&self) -> bool {
        false
    }

    /// Draws `node` directly onto the live Skia [`Canvas`] via `ctx` (bypassing
    /// `PluginPictureCache`). Systems overriding this MUST return `true` from
    /// [`Self::paints_directly`].
    fn draw_direct(&self, _store: &NodeStore, _node: NodeId, _ctx: &mut DirectPaintCtx<'_>) {}

    /// Frame-start hook invoked once per painted frame for plugins returning `true` from
    /// [`Self::paints_directly`] (e.g. advancing async decode priority epochs).
    fn begin_frame(&self) {}

    /// Releases any plugin-owned GPU context resources when a Ganesh `DirectContext` is lost.
    fn on_gpu_context_lost(&self) {}

    /// Installs or clears a host wake callback triggered when async plugin work completes.
    fn set_wake_sink(&self, _sink: Option<Arc<dyn Fn() + Send + Sync>>) {}

    /// Clears any coalesced pending wake flag after the host consumes `PluginInvalidated`.
    fn clear_wake_pending(&self) {}

    /// Whether [`Self::paint`] composites only like `SrcOver` (or calls
    /// [`PluginCanvas::isolate`] itself before a `Clear` / `Src` blend). The default `false`
    /// composites the plugin's picture through its own layer, so a `canvas.clear(..)` never
    /// punches through the backdrop; plugins that guarantee `SrcOver` skip that layer.
    fn composites_src_over(&self) -> bool {
        false
    }

    /// Declarative bitset of other table slots whose changes (including attach/detach) must
    /// invalidate cached pictures for nodes carrying this plugin's table.
    fn watched_slots(&self) -> TableSet {
        TableSet::EMPTY
    }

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

    /// Opt-in flag indicating this plugin holds per-node state cleaned up in [`Self::remove_node`].
    ///
    /// Stateless plugins leave the default `false` so bulk unmounts skip them with zero vtable
    /// calls. Systems overriding [`Self::remove_node`] MUST return `true`.
    fn may_handle_remove_node(&self) -> bool { false }

    /// Cleans up per-node plugin state when `node` detaches this table or is removed.
    fn remove_node(&self, _node: NodeId) {}

    /// Clears all per-node plugin state when the owning backend is reset.
    fn reset(&self) {}

    /// Releases cached plugin memory in response to OS memory pressure.
    fn trim_memory(&self, _level: crate::gpu::MemoryPressureLevel) {}

    /// When `true`, nodes carrying this plugin's table suppress default `TextContent` painting.
    fn suppresses_text_content(&self) -> bool { false }

    /// Optional focused-node editing handler exposed by editable-control plugins.
    fn edit_handler(&self) -> Option<&dyn crate::text::edit_host::SkiaEditHandler> { None }
}

/// Zero-allocation iterator over registered [`SkiaTableSystem`]s in registration (paint) order.
pub type SkiaTableSystemsIter<'a> = SlotRegistryIter<'a, Arc<dyn SkiaTableSystem>>;

/// Zero-allocation iterator over plugins matching a `u128` mask in registration paint order.
pub type SkiaMaskedSystemsIter<'a> = MaskedSlotsIter<'a, Arc<dyn SkiaTableSystem>>;

/// Slot-indexed registry of [`SkiaTableSystem`] plugins (`[INV:zero-overhead-component-dispatch]`).
pub struct SkiaTableRegistry {
    slots: SlotRegistry<Arc<dyn SkiaTableSystem>>,
    may_be_time_varying: u128,
    external_texture: u128,
    paints_directly: u128,
    before_background: u128,
    before_borders: u128,
    invalidates_on_children: u128,
    remove_node: u128,
    suppresses_text: u128,
    edit_handlers: u128,
    external_frames: Arc<ExternalFrameRegistry>,
    wake_sink: Option<Arc<dyn Fn() + Send + Sync>>,
    generation: u64,
    removed: RemovedNodeLog,
}

impl Default for SkiaTableRegistry {
    fn default() -> Self { Self::new() }
}

impl SkiaTableRegistry {
    /// Creates an empty [`SkiaTableRegistry`] with a fresh [`ExternalFrameRegistry`].
    pub fn new() -> Self {
        Self {
            slots: SlotRegistry::new(),
            may_be_time_varying: 0,
            external_texture: 0,
            paints_directly: 0,
            before_background: 0,
            before_borders: 0,
            invalidates_on_children: 0,
            remove_node: 0,
            suppresses_text: 0,
            edit_handlers: 0,
            external_frames: Arc::new(ExternalFrameRegistry::new()),
            wake_sink: None,
            generation: crate::next_plugin_epoch(),
            removed: RemovedNodeLog::new(),
        }
    }

    /// Returns the shared [`ExternalFrameRegistry`] for live camera/video textures.
    #[inline] pub fn external_frames(&self) -> &Arc<ExternalFrameRegistry> { &self.external_frames }
    /// Replaces the shared [`ExternalFrameRegistry`] used by external-texture plugins.
    pub fn set_external_frames(&mut self, registry: Arc<ExternalFrameRegistry>) -> &mut Self { self.external_frames = registry; self }
    /// Registers an [`ExternalFrameSource`] in this registry's [`ExternalFrameRegistry`].
    pub fn register_external_frame_source(&self, source: Arc<dyn ExternalFrameSource>) -> ExternalSourceHandle { self.external_frames.register(source) }

    /// Registers a [`SkiaTableSystem`] plugin for its [`SkiaTableSystem::slot`] and refreshes dispatch bitmasks.
    pub fn register<S: SkiaTableSystem>(&mut self, system: S) -> &mut Self {
        let slot = system.slot();
        let watched = system.watched_slots();
        let tv = system.may_be_time_varying();
        let ext = system.is_external_texture_system();
        let direct = system.paints_directly();
        let phase = system.paint_phase();
        let bg = phase == SkiaPaintPhase::BeforeBackground;
        let bb = phase == SkiaPaintPhase::BeforeBorders;
        let inv_children = system.invalidates_on_children();
        let handles_remove = system.may_handle_remove_node();
        let supp_text = system.suppresses_text_content();
        let has_edit = system.edit_handler().is_some();
        if let Some(ref sink) = self.wake_sink {
            system.set_wake_sink(Some(Arc::clone(sink)));
        }
        self.slots.register(slot, Arc::new(system), watched);
        let bit = slot.bit();
        self.may_be_time_varying = (self.may_be_time_varying & !bit) | if tv { bit } else { 0 };
        self.external_texture = (self.external_texture & !bit) | if ext { bit } else { 0 };
        self.paints_directly = (self.paints_directly & !bit) | if direct { bit } else { 0 };
        self.before_background = (self.before_background & !bit) | if bg { bit } else { 0 };
        self.before_borders = (self.before_borders & !bit) | if bb { bit } else { 0 };
        self.invalidates_on_children = (self.invalidates_on_children & !bit) | if inv_children { bit } else { 0 };
        self.remove_node = (self.remove_node & !bit) | if handles_remove { bit } else { 0 };
        self.suppresses_text = (self.suppresses_text & !bit) | if supp_text { bit } else { 0 };
        self.edit_handlers = (self.edit_handlers & !bit) | if has_edit { bit } else { 0 };
        self.generation = crate::next_plugin_epoch();
        self
    }

    /// Returns `true` when no [`SkiaTableSystem`] plugins are registered.
    #[inline] pub fn is_empty(&self) -> bool { self.slots.is_empty() }
    /// Returns the number of registered plugins.
    #[inline] pub fn len(&self) -> usize { self.slots.len() }
    /// Bitmask of all registered table slots.
    #[inline] pub fn registered_mask(&self) -> u128 { self.slots.registered_mask() }
    /// Bitmask of slots whose plugins may be time-varying.
    #[inline] pub fn may_be_time_varying_mask(&self) -> u128 { self.may_be_time_varying }
    /// Bitmask of slots supplying live external textures.
    #[inline] pub fn external_texture_mask(&self) -> u128 { self.external_texture }
    /// Bitmask of slots painting directly onto the live Skia canvas.
    #[inline] pub fn paints_directly_mask(&self) -> u128 { self.paints_directly }
    /// Bitmask of slots painting in [`SkiaPaintPhase::BeforeBackground`].
    #[inline] pub fn before_background_mask(&self) -> u128 { self.before_background }
    /// Bitmask of slots painting in [`SkiaPaintPhase::BeforeBorders`].
    #[inline] pub fn before_borders_mask(&self) -> u128 { self.before_borders }
    /// Bitmask of slots painting in [`SkiaPaintPhase::Foreground`].
    #[inline] pub fn foreground_mask(&self) -> u128 {
        self.slots.registered_mask() & !(self.before_background | self.before_borders)
    }
    /// Bitmask of slots invalidated when a node's child list changes.
    #[inline] pub fn invalidates_on_children_mask(&self) -> u128 { self.invalidates_on_children }
    /// Bitmask of slots handling per-node removal cleanup.
    #[inline] pub fn remove_node_mask(&self) -> u128 { self.remove_node }
    /// Bitmask of slots suppressing default `TextContent` painting.
    #[inline] pub fn suppresses_text_mask(&self) -> u128 { self.suppresses_text }
    /// Finds the registered plugin owning editable control `node`, if any.
    #[inline]
    pub fn edit_system_for(&self, store: &NodeStore, node: NodeId) -> Option<&Arc<dyn SkiaTableSystem>> {
        let mask = if self.edit_handlers == 0 { 0 } else { store.node_tables(node).raw() & self.edit_handlers };
        if mask == 0 { return None; }
        self.slots
            .iter_masked(mask)
            .find(|sys| sys.edit_handler().is_some_and(|h| h.handles_node(store, node)))
    }
    /// Finds the [`crate::text::edit_host::SkiaEditHandler`] owning `node`, if any.
    #[inline]
    pub fn edit_handler_for(&self, store: &NodeStore, node: NodeId) -> Option<&dyn crate::text::edit_host::SkiaEditHandler> {
        self.edit_system_for(store, node).and_then(|s| s.edit_handler())
    }
    /// Visits every registered [`crate::text::edit_host::SkiaEditHandler`] in registration order.
    #[inline]
    pub fn for_each_edit_handler(&self, mut f: impl FnMut(&dyn crate::text::edit_host::SkiaEditHandler)) {
        if self.edit_handlers != 0 {
            self.slots.for_each_in_mask(self.edit_handlers, |sys| {
                if let Some(h) = sys.edit_handler() { f(h); }
            });
        }
    }
    /// Returns `true` if `f` returns `true` for any registered [`crate::text::edit_host::SkiaEditHandler`].
    #[inline]
    pub fn any_edit_handler(&self, mut f: impl FnMut(&dyn crate::text::edit_host::SkiaEditHandler) -> bool) -> bool {
        self.edit_handlers != 0 && self.slots.any_in_mask(self.edit_handlers, |sys| sys.edit_handler().is_some_and(&mut f))
    }
    /// Returns the first `Some(R)` produced by `f` across registered [`crate::text::edit_host::SkiaEditHandler`]s.
    #[inline]
    pub fn find_edit_handler<R>(&self, mut f: impl FnMut(&dyn crate::text::edit_host::SkiaEditHandler) -> Option<R>) -> Option<R> {
        if self.edit_handlers == 0 { return None; }
        let mut out = None;
        self.slots.for_each_in_mask(self.edit_handlers, |sys| {
            if out.is_none() && let Some(h) = sys.edit_handler() { out = f(h); }
        });
        out
    }
    /// Bitmask of registered plugin slots watching mutations to `slot`.
    #[inline] pub fn watchers_of(&self, slot: TableSlot) -> u128 { self.slots.watchers_of(slot) }
    /// Registered slots in deterministic registration/paint order.
    #[inline] pub fn order_slots(&self) -> &[TableSlot] { self.slots.order_slots() }
    /// Returns `true` if any registered plugin supplies live external textures.
    #[inline] pub fn has_external_texture_systems(&self) -> bool { self.external_texture != 0 }
    /// Monotonic generation bumped whenever a plugin is registered.
    #[inline] pub fn generation(&self) -> u64 { self.generation }
    /// Looks up the plugin registered for `slot`.
    #[inline] pub fn get(&self, slot: TableSlot) -> Option<&Arc<dyn SkiaTableSystem>> { self.slots.get(slot) }
    /// Iterates over all registered plugins in paint order.
    #[inline] pub fn iter(&self) -> SkiaTableSystemsIter<'_> { self.slots.iter() }
    /// Bitmask of registered plugin slots currently attached to `node`.
    #[inline] pub fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 {
        self.slots.active_mask(store, node)
    }

    /// Bitmask of registered plugin slots attached to `node` for `phase`.
    #[inline]
    pub fn active_phase_mask(&self, store: &NodeStore, node: NodeId, phase: SkiaPaintPhase) -> u128 {
        let bits = match phase {
            SkiaPaintPhase::BeforeBackground => self.before_background,
            SkiaPaintPhase::BeforeBorders => self.before_borders,
            SkiaPaintPhase::Foreground => self.foreground_mask(),
        };
        if bits == 0 { 0 } else { store.node_tables(node).raw() & bits }
    }
    /// Returns `true` if `node` carries any registered plugin table.
    #[inline] pub fn has_any_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_mask(store, node) != 0 }
    /// Returns `true` if `node` carries any foreground plugin table.
    #[inline] pub fn has_foreground_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_phase_mask(store, node, SkiaPaintPhase::Foreground) != 0 }
    /// Returns `true` if `node` carries any `BeforeBackground` plugin table.
    #[inline] pub fn has_before_background_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_phase_mask(store, node, SkiaPaintPhase::BeforeBackground) != 0 }
    /// Returns `true` if `node` carries any `BeforeBorders` plugin table.
    #[inline] pub fn has_before_borders_on(&self, store: &NodeStore, node: NodeId) -> bool { self.active_phase_mask(store, node, SkiaPaintPhase::BeforeBorders) != 0 }

    /// Invokes `f` for each plugin in `mask` in registration order (0/1-bit fast path).
    #[inline]
    pub fn for_each_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn SkiaTableSystem>)) {
        self.slots.for_each_in_mask(mask, f);
    }

    /// Returns `true` if `f` returns `true` for any plugin in `mask` (0/1-bit fast path).
    #[inline]
    pub fn any_in_mask(&self, mask: u128, f: impl FnMut(&Arc<dyn SkiaTableSystem>) -> bool) -> bool {
        self.slots.any_in_mask(mask, f)
    }

    /// The registered plugins whose table is attached to `node`, in registration (paint) order.
    #[inline]
    pub fn attached<'s>(&'s self, store: &NodeStore, node: NodeId) -> SkiaMaskedSystemsIter<'s> {
        self.slots.iter_masked(self.active_mask(store, node))
    }

    /// Notifies opting-in plugins of `node`'s removal and appends `node` to the removed-node log.
    pub fn remove_node(&mut self, node: NodeId) {
        if self.remove_node != 0 {
            self.slots.for_each_in_mask(self.remove_node, |sys| sys.remove_node(node));
        }
        self.removed.push(node);
    }
    #[inline] pub(crate) fn removed_nodes(&self) -> &RemovedNodeLog { &self.removed }
    /// Resets all registered plugins, edit handlers, and starts a fresh removed-node log.
    pub fn reset(&mut self) {
        for sys in self.slots.iter() {
            sys.reset();
            if let Some(h) = sys.edit_handler() { h.reset_edit_state(); }
        }
        self.removed = RemovedNodeLog::new();
    }
    /// Forwards OS memory pressure `level` to every registered plugin.
    pub fn trim_memory(&self, level: crate::gpu::MemoryPressureLevel) {
        for sys in self.slots.iter() { sys.trim_memory(level); }
    }
    /// Invokes [`SkiaTableSystem::begin_frame`] on all direct-painting plugins once per frame.
    #[inline]
    pub fn begin_frame(&self) {
        if self.paints_directly != 0 {
            self.slots.for_each_in_mask(self.paints_directly, |sys| sys.begin_frame());
        }
    }
    /// Notifies all registered plugins that the active Ganesh GPU context was lost.
    pub fn on_gpu_context_lost(&self) {
        for sys in self.slots.iter() { sys.on_gpu_context_lost(); }
    }
    /// Installs or clears the async plugin wake callback on all current and future plugins.
    pub fn set_wake_sink(&mut self, sink: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.wake_sink = sink.clone();
        for sys in self.slots.iter() { sys.set_wake_sink(sink.clone()); }
    }
    /// Clears coalesced wake flags on all registered plugins.
    pub fn clear_wake_pending(&self) {
        for sys in self.slots.iter() { sys.clear_wake_pending(); }
    }
}

impl nativeview_compositor::CompositorPlugins for SkiaTableRegistry {
    #[inline] fn is_empty(&self) -> bool { SkiaTableRegistry::is_empty(self) }
    #[inline] fn has_slot(&self, slot: TableSlot) -> bool { self.get(slot).is_some() }
    #[inline] fn active_mask(&self, store: &NodeStore, node: NodeId) -> u128 { SkiaTableRegistry::active_mask(self, store, node) }
    #[inline] fn before_background_mask(&self) -> u128 { SkiaTableRegistry::before_background_mask(self) }
    #[inline] fn before_borders_mask(&self) -> u128 { SkiaTableRegistry::before_borders_mask(self) }
    #[inline] fn foreground_mask(&self) -> u128 { SkiaTableRegistry::foreground_mask(self) }
    #[inline] fn suppresses_text_mask(&self) -> u128 { SkiaTableRegistry::suppresses_text_mask(self) }
}

/// Test plugins: fills `(x, y, w, h)` (node-local logical units) with `color`.
#[cfg(test)]
pub(crate) fn fill_test_rect(
    target: &PluginCanvas<'_>,
    (x, y, w, h): (f32, f32, f32, f32),
    color: nativeview_abi::ColorRgba,
) {
    let skia_color = skia_safe::Color::from_argb(color.a, color.r, color.g, color.b);
    let paint = skia_safe::Paint::new(skia_safe::Color4f::from(skia_color), None);
    target.canvas().draw_rect(skia_safe::Rect::from_xywh(x, y, w, h), &paint);
}
