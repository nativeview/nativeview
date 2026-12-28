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

/// Frame-scoped painter passed to [`PaintLayer::paint_with_ctx`], giving post-scene overlays
/// access to the Skia canvas plus reusable subtree painting through the presenter's warm font,
/// text-blob, shadow, plugin, and GPU caches.
pub struct LayerPaintCtx<'a> {
    canvas: &'a skia_safe::Canvas,
    scale_factor: f32,
    renderer: &'a crate::SkiaCanvasRenderer,
    plugins: Option<crate::gpu::SkiaPluginContext<'a>>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&'a mut skia_safe::gpu::DirectContext>,
}

impl<'a> LayerPaintCtx<'a> {
    /// Creates a CPU-backed [`LayerPaintCtx`].
    #[inline]
    pub(crate) fn new(
        canvas: &'a skia_safe::Canvas,
        scale_factor: f32,
        renderer: &'a crate::SkiaCanvasRenderer,
        plugins: Option<crate::gpu::SkiaPluginContext<'a>>,
    ) -> Self {
        Self {
            canvas,
            scale_factor,
            renderer,
            plugins,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            direct_context: None,
        }
    }

    /// Creates a GPU-backed [`LayerPaintCtx`].
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    #[inline]
    pub(crate) fn new_gpu(
        canvas: &'a skia_safe::Canvas,
        scale_factor: f32,
        renderer: &'a crate::SkiaCanvasRenderer,
        plugins: Option<crate::gpu::SkiaPluginContext<'a>>,
        direct_context: Option<&'a mut skia_safe::gpu::DirectContext>,
    ) -> Self {
        Self { canvas, scale_factor, renderer, plugins, direct_context }
    }

    /// Target Skia canvas in physical pixel coordinates.
    #[inline]
    pub fn sk_target(&self) -> &skia_safe::Canvas {
        self.canvas
    }

    /// Sanitized display scale factor.
    #[inline]
    pub fn scale_factor(&self) -> f32 {
        crate::gpu::sanitize_scale_factor(self.scale_factor)
    }

    /// Paints a laid-out [`crate::CompositorScene`] (e.g. a subtree captured via
    /// [`crate::SkiaBackend::snapshot_subtree`]) at logical `offset`, optionally clipped to
    /// logical rounded rect `clip`, sharing the presenter's caches and plugins.
    pub fn paint_scene_at(
        &mut self,
        scene: &crate::CompositorScene,
        offset: (f32, f32),
        clip: Option<skia_safe::RRect>,
    ) {
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        let dc = self.direct_context.as_deref_mut();
        paint_scene_at_inner(
            self.renderer,
            scene,
            self.canvas,
            self.scale_factor,
            offset,
            clip,
            self.plugins,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            dc,
        );
    }

    /// Runs `f` with a logical-space [`crate::PluginCanvas`] scaled by `self.scale_factor()` and
    /// backed by the presenter's warm `TextBlob` LRU cache (zero steady-state shaping allocations).
    pub fn with_plugin_target<R>(
        &mut self,
        width: f32,
        height: f32,
        inherited_text_color: nativeview_store::Rgba,
        is_dark_color_scheme: bool,
        f: impl FnOnce(&crate::PluginCanvas<'_>) -> R,
    ) -> R {
        let scale = self.scale_factor();
        let saved = self.canvas.save();
        if (scale - 1.0).abs() > f32::EPSILON {
            self.canvas.scale((scale, scale));
        }
        let out = self.renderer.with_plugin_target(
            self.canvas,
            width,
            height,
            inherited_text_color,
            is_dark_color_scheme,
            f,
        );
        self.canvas.restore_to_count(saved);
        out
    }
}

struct CachedLayerTextDriver<'a> {
    renderer: &'a crate::SkiaCanvasRenderer,
}

impl crate::table_system::PluginTextDriver for CachedLayerTextDriver<'_> {
    fn measure_text(&self, text: &str, s: crate::PluginTextStyle) -> (f32, f32) {
        self.renderer
            .text_engine
            .measure_text_styled(text, s.font_size, s.font_weight, s.monospace, None)
    }

    fn draw_text(
        &self,
        canvas: &skia_safe::Canvas,
        text: &str,
        x: f32,
        y: f32,
        s: crate::PluginTextStyle,
    ) {
        let mut paint = skia_safe::Paint::default();
        paint
            .set_anti_alias(true)
            .set_style(skia_safe::PaintStyle::Fill)
            .set_color(skia_safe::Color::from_argb(s.color.a(), s.color.r(), s.color.g(), s.color.b()));
        let params = crate::text_cache::TextLayoutParams::new(
            s.font_size,
            s.font_weight,
            crate::text::TextAlign::Left,
            None,
            0.0,
        )
        .with_monospace(s.monospace);
        if self.renderer.text_engine.has_system_fonts()
            && let Some(blob) = self.renderer.caches.borrow_mut().get_or_build_text_blob(
                &self.renderer.font_mgr,
                &self.renderer.text_engine,
                text,
                params,
            )
        {
            canvas.draw_text_blob(&blob, (x, y), &paint);
            return;
        }
        let (tw, th) = self.renderer.text_engine.measure_text_uncached(text, s.font_size, s.font_weight, None);
        crate::gpu::skia_primitives::draw_bitmap_text_skia(
            canvas,
            &mut paint,
            &crate::gpu::skia_primitives::TextDrawParams {
                rect: nativeview_engine::LayoutRect { x, y, width: tw.max(1.0), height: th.max(1.0) },
                text,
                font_size: s.font_size,
                font_weight: s.font_weight,
                text_align: crate::text::TextAlign::Left,
                color: nativeview_abi::ColorRgba::from(s.color),
            },
        );
    }
}

fn scale_rrect(rr: skia_safe::RRect, scale: f32) -> skia_safe::RRect {
    use skia_safe::rrect::Corner;
    let r = rr.rect();
    let c = |corner| {
        let v = rr.radii(corner);
        skia_safe::Vector::new(v.x * scale, v.y * scale)
    };
    skia_safe::RRect::new_rect_radii(
        skia_safe::Rect::from_xywh(r.left * scale, r.top * scale, r.width() * scale, r.height() * scale),
        &[c(Corner::UpperLeft), c(Corner::UpperRight), c(Corner::LowerRight), c(Corner::LowerLeft)],
    )
}

#[allow(clippy::too_many_arguments)]
fn paint_scene_at_inner(
    renderer: &crate::SkiaCanvasRenderer,
    scene: &crate::CompositorScene,
    canvas: &skia_safe::Canvas,
    scale_factor: f32,
    offset: (f32, f32),
    clip: Option<skia_safe::RRect>,
    plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
    #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
    direct_context: Option<&mut skia_safe::gpu::DirectContext>,
) {
    let scale = crate::gpu::sanitize_scale_factor(scale_factor);
    let saved = canvas.save();
    if let Some(rr) = clip {
        canvas.clip_rrect(scale_rrect(rr, scale), skia_safe::ClipOp::Intersect, true);
    }
    if offset.0 != 0.0 || offset.1 != 0.0 {
        canvas.translate((offset.0 * scale, offset.1 * scale));
    }
    // Only cull to explicit clip bounds; unclipped subtrees (e.g. lifted triggers with
    // `overflow: visible` floating badges) must not cull overhanging children outside `root_rect`.
    let bounds = clip.map(|rr| {
        let r = rr.rect();
        nativeview_engine::LayoutRect {
            x: r.left - offset.0,
            y: r.top - offset.1,
            width: r.width().max(0.0),
            height: r.height().max(0.0),
        }
    });
    let mut caches = renderer.caches.borrow_mut();
    crate::retained::paint_scene_nested_onto_skia_target(
        scene,
        canvas,
        &renderer.font_mgr,
        &renderer.text_engine,
        &mut caches,
        scale,
        plugins,
        bounds,
        #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
        direct_context,
    );
    canvas.restore_to_count(saved);
}

impl crate::SkiaCanvasRenderer {
    /// Paints a laid-out [`crate::CompositorScene`] onto `target` at logical `offset` with
    /// optional logical rounded clip `clip`.
    pub fn paint_scene_at(
        &self,
        scene: &crate::CompositorScene,
        target: &skia_safe::Canvas,
        scale_factor: f32,
        offset: (f32, f32),
        clip: Option<skia_safe::RRect>,
        plugins: Option<crate::gpu::SkiaPluginContext<'_>>,
    ) {
        paint_scene_at_inner(
            self,
            scene,
            target,
            scale_factor,
            offset,
            clip,
            plugins,
            #[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
            None,
        );
    }

    /// Runs `f` with a [`crate::PluginCanvas`] whose `draw_text` uses this renderer's warm
    /// `TextBlob` LRU cache (zero steady-state shaping allocations).
    pub fn with_plugin_target<R>(
        &self,
        canvas: &skia_safe::Canvas,
        width: f32,
        height: f32,
        inherited_text_color: nativeview_store::Rgba,
        is_dark_color_scheme: bool,
        f: impl FnOnce(&crate::PluginCanvas<'_>) -> R,
    ) -> R {
        let driver = CachedLayerTextDriver { renderer: self };
        let target = crate::PluginCanvas::with_text_driver(
            canvas,
            width,
            height,
            inherited_text_color,
            false,
            is_dark_color_scheme,
            Some(&driver),
        );
        f(&target)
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

    /// Paints this overlay with access to the presenter's [`LayerPaintCtx`] (e.g. to paint
    /// laid-out [`crate::CompositorScene`] subtrees sharing GPU, font, and plugin caches).
    /// Defaults to [`Self::paint`].
    #[inline]
    fn paint_with_ctx(&self, ctx: &mut LayerPaintCtx<'_>) {
        self.paint(ctx.sk_target(), ctx.scale_factor());
    }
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
