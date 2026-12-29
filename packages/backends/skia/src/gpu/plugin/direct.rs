//! Generic direct-paint plugin context (`DirectPaintCtx`, `DirectPaintGpu`, `DirectPluginCache`)
//! and unified plugin-op dispatch (`draw_plugin_op`) shared by flat `DisplayList` and retained
//! `CompositorScene` Skia replay.
//!
//! Direct-paint plugins (`Image`, future `Video`, `Lottie`, `PDF`, `Canvas`) bypass
//! `PluginPictureCache` and draw straight onto the live frame's Skia [`Canvas`] while storing
//! per-presenter GPU/CPU caches inside `SkiaRendererCaches::direct_caches`, which automatically
//! enforces `[INV:gpu-context-loss-drop-order]`.

use std::any::TypeId;
use std::ptr::NonNull;

use nativeview_engine::LayoutRect;
pub use nativeview_resources::external_frame::ExternalMirrorMode;
use nativeview_resources::external_frame::{
    ExternalFrameLease, ExternalFrameRegistry, ExternalTextureId,
};
use nativeview_store::{NodeId, Rgba, TableSlot};
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use skia_safe::gpu::DirectContext;
use skia_safe::{Canvas, Font, FontMgr, Paint};

use crate::gpu::external_texture::draw_external_texture;
use crate::gpu::renderer_cache::SkiaRendererCaches;
use crate::gpu::skia_primitives::apply_clip;
use crate::gpu::{MemoryPressureLevel, SkiaPluginContext};
use crate::gpu::text_blob::{configure_skia_font, resolve_typeface_with_variations, TypefaceResolveCtx};
use crate::table_system::{
    draw_shaped_or_bitmap, PluginTextCtx, PluginTextStyle, RemovedNodeLog, SkiaPaintPhase,
    StyledTextDraw,
};
use crate::text::CosmicTextEngine;

/// Pre-computed source and destination rectangles (`[x, y, width, height]`) for an external
/// texture draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureRects {
    /// Source crop rectangle in oriented effective frame pixels (`[x, y, w, h]`).
    pub src: [f32; 4],
    /// Destination rectangle in canvas logical coordinates (`[x, y, w, h]`).
    pub dst: [f32; 4],
}

/// Skia GPU resampling filter policy for live external textures.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Auto)]
pub enum TextureFilter {
    /// Automatic: nearest at exact 1:1 device pixels, linear + mipmaps when minifying, linear when magnifying.
    #[default]
    Auto = 0,
    /// Point / nearest-neighbor sampling (pixel art / crisp edges).
    Nearest = 1,
    /// Bilinear filtering without mipmaps.
    Linear = 2,
    /// High-quality filtering: nearest at 1:1, linear + mipmaps when minifying, cubic Mitchell when magnifying.
    Mipmap = 3,
}

/// Declarative live external-texture binding returned by [`crate::SkiaTableSystem::external_texture`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExternalTextureBinding {
    /// Live external texture identifier registered in [`ExternalFrameRegistry`].
    pub texture_id: ExternalTextureId,
    /// Source crop and destination layout rectangles.
    pub rects: TextureRects,
    /// Resampling filter policy for GPU/CPU blitting.
    pub filter: TextureFilter,
    /// Mirroring mode applied when sampling the external frame.
    pub mirror: ExternalMirrorMode,
    /// Explicit clockwise quarter-turn override (`0..=3`), or `None` to follow `frame.rotation_deg`.
    pub quarter_turns: Option<u8>,
}

/// Zero-allocation stack query handed to [`crate::SkiaTableSystem::external_texture`] so plugins can
/// acquire the live frame's oriented `(eff_w, eff_h)` and pre-compute [`TextureRects`].
pub struct ExternalTextureQuery<'a> {
    registry: Option<&'a ExternalFrameRegistry>,
    fixed_size: Option<(u32, u32, u16)>,
    acquired: Option<(ExternalTextureId, ExternalFrameLease)>,
    missed: Option<ExternalTextureId>,
}

impl<'a> ExternalTextureQuery<'a> {
    /// Creates a live query backed by `registry`.
    #[inline]
    pub fn new(registry: &'a ExternalFrameRegistry) -> Self {
        Self { registry: Some(registry), fixed_size: None, acquired: None, missed: None }
    }

    /// Creates a synthetic fixed-dimension query (for unit tests without a live frame hub).
    #[inline]
    pub const fn fixed_size(width: u32, height: u32) -> Self {
        Self::fixed_size_rotated(width, height, 0)
    }

    /// Creates a synthetic fixed-dimension query with an explicit frame rotation in degrees.
    #[inline]
    pub const fn fixed_size_rotated(width: u32, height: u32, rotation_deg: u16) -> Self {
        Self { registry: None, fixed_size: Some((width, height, rotation_deg)), acquired: None, missed: None }
    }

    /// Acquires the latest frame for `texture_id` and returns its oriented `(eff_w, eff_h)`
    /// accounting for `quarter_turns` (or the frame's own `rotation_deg`).
    #[inline]
    pub fn acquire_oriented_size(
        &mut self,
        texture_id: ExternalTextureId,
        quarter_turns: Option<u8>,
    ) -> Option<(u32, u32)> {
        if !texture_id.is_valid() {
            return None;
        }
        if let Some(reg) = self.registry {
            let Some(lease) = reg.acquire_latest(texture_id) else {
                self.missed = Some(texture_id);
                return None;
            };
            let f = lease.frame();
            let turns = quarter_turns.unwrap_or((f.rotation_deg / 90) as u8) & 3;
            let dims = if turns & 1 == 1 { (f.height, f.width) } else { (f.width, f.height) };
            self.acquired = Some((texture_id, lease));
            Some(dims)
        } else if let Some((w, h, rot)) = self.fixed_size {
            let turns = quarter_turns.unwrap_or((rot / 90) as u8) & 3;
            Some(if turns & 1 == 1 { (h, w) } else { (w, h) })
        } else {
            None
        }
    }

    #[inline]
    pub(crate) fn take_acquired(&mut self) -> Option<(ExternalTextureId, ExternalFrameLease)> {
        self.acquired.take()
    }

    #[inline]
    pub(crate) fn missed_texture_id(&self) -> Option<ExternalTextureId> {
        self.missed
    }
}

/// Opaque per-presenter state owned by a direct-painting [`crate::SkiaTableSystem`] inside
/// `SkiaRendererCaches` so GPU-backed textures automatically obey
/// `[INV:gpu-context-loss-drop-order]` whenever the presenter evicts GPU caches, switches
/// contexts, trims memory, or drops.
pub trait DirectPluginCache: 'static {
    /// Drops GPU-backed entries (and any non-zero `context_tag` entries).
    fn evict_gpu(&mut self);
    /// Releases cached memory in response to OS memory pressure (`Background` and `Critical` must
    /// also release all GPU-backed entries).
    fn trim_memory(&mut self, level: MemoryPressureLevel);
    /// Clears all cached entries.
    fn clear(&mut self);
    /// Drops cached per-node entries for nodes removed since the last frame.
    fn forget_removed_nodes(&mut self, _log: &RemovedNodeLog) {}
    /// Seeds a freshly created cache with the presenter's current removal-log cursor so
    /// first-frame removals are never silently skipped.
    fn init_removed_cursor(&mut self, _cursor: super::RemovedNodeCursor) {}
}

pub(crate) enum CacheOp<'a> { EvictGpu, Trim(MemoryPressureLevel), Clear, Forget(&'a RemovedNodeLog), Drop }

/// Type-tagged per-presenter [`DirectPluginCache`] slot owning a boxed `T` without `Any::downcast_ref`.
pub(crate) struct DirectCacheEntry {
    slot: TableSlot,
    type_id: TypeId,
    ptr: NonNull<()>,
    op: unsafe fn(NonNull<()>, CacheOp<'_>),
}

impl DirectCacheEntry {
    pub(crate) fn new<T: DirectPluginCache>(slot: TableSlot, val: T) -> Self {
        unsafe fn dispatch<T: DirectPluginCache>(p: NonNull<()>, op: CacheOp<'_>) {
            // SAFETY: caller guarantees `p` came from `Box::into_raw(Box::new(val: T))` with exclusive access.
            unsafe { match op {
                CacheOp::EvictGpu => p.cast::<T>().as_mut().evict_gpu(),
                CacheOp::Trim(l) => p.cast::<T>().as_mut().trim_memory(l),
                CacheOp::Clear => p.cast::<T>().as_mut().clear(),
                CacheOp::Forget(log) => p.cast::<T>().as_mut().forget_removed_nodes(log),
                CacheOp::Drop => drop(Box::from_raw(p.cast::<T>().as_ptr())),
            } }
        }
        let ptr = Box::into_non_null(Box::new(val)).cast::<()>();
        Self { slot, type_id: TypeId::of::<T>(), ptr, op: dispatch::<T> }
    }

    #[inline] pub(crate) fn slot(&self) -> TableSlot { self.slot }
    // SAFETY: `type_id == TypeId::of::<T>()` guarantees `self.ptr` points to a live `T`.
    #[inline] pub(crate) fn get<T: DirectPluginCache>(&self) -> Option<&T> {
        (self.type_id == TypeId::of::<T>()).then(|| {
            // SAFETY: checked `type_id == TypeId::of::<T>()` above.
            unsafe { self.ptr.cast::<T>().as_ref() }
        })
    }
    #[inline] pub(crate) fn get_mut<T: DirectPluginCache>(&mut self) -> Option<&mut T> {
        (self.type_id == TypeId::of::<T>()).then(|| {
            // SAFETY: checked `type_id == TypeId::of::<T>()` above with `&mut self`.
            unsafe { self.ptr.cast::<T>().as_mut() }
        })
    }
    #[inline] pub(crate) fn run(&mut self, op: CacheOp<'_>) {
        // SAFETY: `self.ptr` is live and matches `self.op`; `&mut self` ensures exclusive access.
        unsafe { (self.op)(self.ptr, op) };
    }
}
impl Drop for DirectCacheEntry { fn drop(&mut self) { self.run(CacheOp::Drop); } }

/// Scoped GPU upload handle paired with [`DirectPaintCtx::with_cache`] so plugins can borrow
/// their per-presenter [`DirectPluginCache`] and the active GPU `DirectContext` simultaneously
/// with zero heap allocations.
pub struct DirectPaintGpu<'a> {
    context_tag: u32,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&'a mut DirectContext>,
    #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
    _marker: std::marker::PhantomData<&'a mut ()>,
}

impl DirectPaintGpu<'_> {
    /// Active Ganesh GPU context tag (`0` for CPU raster / abandoned context, non-zero for live GPU).
    #[inline]
    pub fn context_tag(&self) -> u32 {
        self.context_tag
    }

    /// Mutable access to the active Skia Ganesh [`DirectContext`], if rendering on a live GPU surface.
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    #[inline]
    pub fn direct_context(&mut self) -> Option<&mut DirectContext> {
        self.direct_context.as_deref_mut()
    }

    /// Uploads a raster `skia_safe::Image` to the active GPU `DirectContext` when live.
    ///
    /// Returns `None` on CPU raster surfaces, abandoned contexts, or if GPU upload fails.
    pub fn upload_texture(
        &mut self,
        raster: &skia_safe::Image,
        mipmapped: bool,
    ) -> Option<skia_safe::Image> {
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        if self.context_tag != 0
            && let Some(dc) = self.direct_context.as_deref_mut()
            && !dc.abandoned()
        {
            let mm = if mipmapped {
                skia_safe::gpu::Mipmapped::Yes
            } else {
                skia_safe::gpu::Mipmapped::No
            };
            return skia_safe::gpu::images::texture_from_image(
                dc,
                raster,
                mm,
                skia_safe::gpu::Budgeted::Yes,
            );
        }
        #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
        let _ = (raster, mipmapped);
        None
    }
}

/// Per-node direct-paint context handed to [`crate::SkiaTableSystem::draw_direct`].
///
/// Exposes the live Skia [`Canvas`], node [`LayoutRect`], rounded corner radius, sanitized display
/// scale factor, GPU context tag, node plugin epoch, shared image paint, per-presenter
/// [`DirectPluginCache`] slot, and optional Ganesh `DirectContext`.
pub struct DirectPaintCtx<'a> {
    canvas: &'a Canvas,
    rect: LayoutRect,
    radius: f32,
    scale_factor: f32,
    opacity: f32,
    inherited_text_color: Rgba,
    font_size: f32,
    font_weight: u16,
    context_tag: u32,
    plugin_epoch: u64,
    image_paint: &'a Paint,
    font_mgr: &'a FontMgr,
    text_engine: &'a CosmicTextEngine,
    caches: &'a mut SkiaRendererCaches,
    current_slot: TableSlot,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&'a mut DirectContext>,
}

impl<'a> DirectPaintCtx<'a> {
    /// Returns the live Skia [`Canvas`] being painted into.
    #[inline]
    pub fn target(&self) -> &'a Canvas {
        self.canvas
    }

    /// Returns the node's logical layout rectangle in canvas coordinates.
    #[inline]
    pub fn rect(&self) -> LayoutRect {
        self.rect
    }

    /// Returns the node's resolved uniform corner radius in logical pixels.
    #[inline]
    pub fn radius(&self) -> f32 {
        self.radius
    }

    /// Returns the sanitized display HiDPI scale factor.
    #[inline]
    pub fn scale_factor(&self) -> f32 {
        self.scale_factor
    }

    /// Returns the pending group opacity (`0.0..=1.0`) for [`SkiaPaintPhase::BeforeBackground`]
    /// plugins that sample the parent backdrop prior to flushing an enclosing opacity layer.
    /// Returns `1.0` for all other phases.
    #[inline]
    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    /// Returns the node's resolved inherited text color (`currentColor`).
    #[inline]
    pub fn inherited_text_color(&self) -> Rgba {
        self.inherited_text_color
    }

    /// Returns the node's resolved logical font size in pixels.
    #[inline]
    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Returns the node's resolved CSS font weight (`100..=900`).
    #[inline]
    pub fn font_weight(&self) -> u16 {
        self.font_weight
    }

    /// Returns the shared [`CosmicTextEngine`] used for shaping and measurement.
    #[inline]
    pub fn text_engine(&self) -> &'a CosmicTextEngine {
        self.text_engine
    }

    /// Skia [`Font`] for a glyph run shaped by [`Self::text_engine`] on `face_id` at `weight`,
    /// resolved through the presenter's typeface LRU: TTC sub-faces the platform `FontMgr` cannot
    /// load directly (CoreText rejects `face_index > 0`) and variable-font `wght` instances
    /// resolve like every other renderer text run. Call it outside
    /// [`CosmicTextEngine::with_font_system`]: resolving a cold face locks the font system.
    pub fn shaped_run_font(
        &mut self,
        face_id: cosmic_text::fontdb::ID,
        weight: u16,
        font_size: f32,
    ) -> Option<Font> {
        let mut ctx = TypefaceResolveCtx {
            font_mgr: self.font_mgr,
            text_engine: self.text_engine,
            base_typefaces: &mut self.caches.base_typefaces,
            hits: &mut self.caches.stats.typeface_hits,
            misses: &mut self.caches.stats.typeface_misses,
        };
        resolve_typeface_with_variations(&mut ctx, face_id, font_size, weight, &[])
            .map(|(tf, embedded_bitmaps)| configure_skia_font(tf, font_size, embedded_bitmaps))
    }

    /// Draws shaped text at top-left `(x, y)` in canvas logical coordinates, reusing the
    /// presenter's warm typeface LRU and shaping scratch buffer with zero steady-state allocations.
    #[inline]
    pub fn draw_text(&mut self, text: &str, x: f32, y: f32, style: PluginTextStyle) {
        if text.is_empty() || style.color.a() == 0 || !x.is_finite() || !y.is_finite() {
            return;
        }
        let mut ctx = TypefaceResolveCtx {
            font_mgr: self.font_mgr,
            text_engine: self.text_engine,
            base_typefaces: &mut self.caches.base_typefaces,
            hits: &mut self.caches.stats.typeface_hits,
            misses: &mut self.caches.stats.typeface_misses,
        };
        draw_shaped_or_bitmap(
            self.canvas,
            &mut ctx,
            &mut self.caches.shaped_scratch,
            &StyledTextDraw::plain(text, x, y, style),
        );
    }

    /// Draws shaped text at top-left `(x, y)` with an optional CSS `font-family` fallback list
    /// and optional line-wrapping width `wrap_width`.
    #[inline]
    pub fn draw_text_styled(
        &mut self,
        text: &str,
        x: f32,
        y: f32,
        style: PluginTextStyle,
        font_family: &str,
        wrap_width: Option<f32>,
    ) {
        if text.is_empty() || style.color.a() == 0 || !x.is_finite() || !y.is_finite() {
            return;
        }
        let mut ctx = TypefaceResolveCtx {
            font_mgr: self.font_mgr,
            text_engine: self.text_engine,
            base_typefaces: &mut self.caches.base_typefaces,
            hits: &mut self.caches.stats.typeface_hits,
            misses: &mut self.caches.stats.typeface_misses,
        };
        draw_shaped_or_bitmap(
            self.canvas,
            &mut ctx,
            &mut self.caches.shaped_scratch,
            &StyledTextDraw {
                text,
                x,
                y,
                style,
                font_family,
                wrap_width,
            },
        );
    }

    /// Records `f` into a reusable `skia_safe::Picture` clipped to `bounds`, allowing direct-paint
    /// plugins to cache expensive text/shape drawing inside [`Self::with_cache`] for zero-alloc
    /// steady-state replay.
    pub fn record_picture(
        &mut self,
        bounds: LayoutRect,
        f: impl FnOnce(&mut DirectPaintCtx<'_>),
    ) -> Option<skia_safe::Picture> {
        let mut recorder = skia_safe::PictureRecorder::new();
        let sk_bounds = skia_safe::Rect::from_xywh(bounds.x, bounds.y, bounds.width, bounds.height);
        let rec_canvas = recorder.begin_recording(sk_bounds, false);
        let mut child = DirectPaintCtx {
            canvas: rec_canvas,
            rect: self.rect,
            radius: self.radius,
            scale_factor: self.scale_factor,
            opacity: self.opacity,
            inherited_text_color: self.inherited_text_color,
            font_size: self.font_size,
            font_weight: self.font_weight,
            context_tag: self.context_tag,
            plugin_epoch: self.plugin_epoch,
            image_paint: self.image_paint,
            font_mgr: self.font_mgr,
            text_engine: self.text_engine,
            caches: self.caches,
            current_slot: self.current_slot,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            direct_context: self.direct_context.as_deref_mut(),
        };
        f(&mut child);
        recorder.finish_recording_as_picture(Some(&sk_bounds))
    }

    /// Active Ganesh GPU context tag (`0` for CPU raster / abandoned context, non-zero for live GPU).
    #[inline]
    pub fn context_tag(&self) -> u32 {
        self.context_tag
    }

    /// Monotonic plugin epoch of the current node (bumped on table row or referenced resource changes).
    #[inline]
    pub fn plugin_epoch(&self) -> u64 {
        self.plugin_epoch
    }

    /// Returns the shared image [`Paint`] configured for high-quality drawing.
    #[inline]
    pub fn draw_paint(&self) -> &'a Paint {
        self.image_paint
    }

    /// Applies the node's rounded-rectangle clip to [`Self::target`].
    #[inline]
    pub fn apply_clip(&self) {
        apply_clip(self.canvas, self.rect, self.radius);
    }

    /// Mutable access to the active Skia Ganesh [`DirectContext`], if rendering on a live GPU surface.
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    #[inline]
    pub fn direct_context(&mut self) -> Option<&mut DirectContext> {
        self.direct_context.as_deref_mut()
    }

    /// Uploads a raster `skia_safe::Image` to the active GPU `DirectContext` when live.
    #[inline]
    pub fn upload_gpu_texture(&mut self, raster: &skia_safe::Image, mipmapped: bool) -> Option<skia_safe::Image> {
        let mut gpu = DirectPaintGpu {
            context_tag: self.context_tag,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            direct_context: self.direct_context.as_deref_mut(),
            #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
            _marker: std::marker::PhantomData,
        };
        gpu.upload_texture(raster, mipmapped)
    }

    /// Gets or creates this plugin's per-presenter [`DirectPluginCache`] (strictly 0-alloc once
    /// initialized) and runs `f` with both the cache and a [`DirectPaintGpu`] upload handle.
    pub fn with_cache<T: DirectPluginCache + Default, R>(
        &mut self,
        f: impl FnOnce(&mut T, &mut DirectPaintGpu<'_>) -> R,
    ) -> R {
        let slot = self.current_slot;
        let seed = self.caches.last_removed_cursor;
        let direct_caches = &mut self.caches.direct_caches;
        let idx = if let Some(pos) = direct_caches.iter().position(|e| e.slot() == slot) {
            if direct_caches[pos].get::<T>().is_none() {
                let mut val = T::default();
                val.init_removed_cursor(seed);
                direct_caches[pos] = DirectCacheEntry::new(slot, val);
            }
            pos
        } else {
            let mut val = T::default();
            val.init_removed_cursor(seed);
            direct_caches.push(DirectCacheEntry::new(slot, val));
            direct_caches.len() - 1
        };
        let cache = direct_caches[idx].get_mut::<T>().expect("DirectCacheEntry TypeId verified");
        let mut gpu = DirectPaintGpu {
            context_tag: self.context_tag,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            direct_context: self.direct_context.as_deref_mut(),
            #[cfg(not(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d")))]
            _marker: std::marker::PhantomData,
        };
        f(cache, &mut gpu)
    }
}

/// Dispatches `LocalPaintOp::Plugin` / `PaintOp::Plugin`: uses precomputed `u128` bitmasks so
/// nodes with no direct-paint or external-texture plugin go straight to `PluginPictureCache` in
/// one mask check.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_plugin_op(
    canvas: &Canvas,
    font_mgr: &FontMgr,
    text_engine: &CosmicTextEngine,
    caches: &mut SkiaRendererCaches,
    image_paint: &Paint,
    node_id: NodeId,
    plugin_epoch: u64,
    phase: SkiaPaintPhase,
    rect: LayoutRect,
    radius: f32,
    scale_factor: f32,
    opacity: f32,
    inherited_text_color: Rgba,
    is_rtl: bool,
    is_dark_color_scheme: bool,
    font_size: f32,
    font_weight: u16,
    context_tag: u32,
    plugins: SkiaPluginContext<'_>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    mut direct_context: Option<&mut DirectContext>,
) {
    let (store, registry) = plugins;
    let draw_pictures = |c: &mut SkiaRendererCaches, paint_mask: u128| {
        let mut tc = PluginTextCtx {
            font_mgr,
            text_engine,
            base_typefaces: &mut c.base_typefaces,
            shaped_scratch: &mut c.shaped_scratch,
            typeface_hits: &mut c.stats.typeface_hits,
            typeface_misses: &mut c.stats.typeface_misses,
        };
        c.plugins.draw(
            canvas,
            node_id,
            plugin_epoch,
            phase,
            paint_mask,
            rect,
            inherited_text_color,
            is_rtl,
            is_dark_color_scheme,
            plugins,
            Some(&mut tc),
        );
    };
    let phase_mask = registry.retained().active_phase_mask(store, node_id, phase);
    let direct_mask = phase_mask & registry.paints_directly_mask();
    let ext_mask = phase_mask & registry.external_texture_mask();
    if direct_mask == 0 && ext_mask == 0 {
        draw_pictures(caches, phase_mask);
        return;
    }
    if direct_mask != 0 {
        registry.retained().for_each_in_mask(direct_mask, |sys| {
            let mut ctx = DirectPaintCtx {
                canvas,
                rect,
                radius,
                scale_factor,
                opacity,
                inherited_text_color,
                font_size,
                font_weight,
                context_tag,
                plugin_epoch,
                image_paint,
                font_mgr,
                text_engine,
                caches,
                current_slot: sys.slot(),
                #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
                direct_context: direct_context.as_deref_mut(),
            };
            sys.draw_direct(store, node_id, &mut ctx);
        });
    }
    if ext_mask != 0 {
        registry.retained().for_each_in_mask(ext_mask, |sys| {
            let mut query = ExternalTextureQuery::new(registry.external_frames());
            if let Some(binding) = sys.external_texture(store, node_id, rect, &mut query) {
                draw_external_texture(
                    canvas,
                    caches,
                    image_paint,
                    rect,
                    radius,
                    registry.external_frames(),
                    binding,
                    query.take_acquired(),
                    context_tag,
                    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
                    direct_context.as_deref_mut(),
                );
            } else if let Some(missed) = query.missed_texture_id() {
                caches.external_textures.evict_texture(missed);
            }
        });
    }
    let paint_mask = phase_mask & !direct_mask & !ext_mask;
    if paint_mask != 0 {
        draw_pictures(caches, paint_mask);
    }
}
