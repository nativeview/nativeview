//! Plugin recording target ([`PluginCanvas`]), text driver, and shaped/bitmap text helper.

use std::cell::{Cell, RefCell};

use nativeview_abi::{ColorRgba, NvParamOverride};
use nativeview_engine::LayoutRect;
use nativeview_store::lru::{FastBuildHasher, SlabLru};
use nativeview_store::Rgba;
use skia_safe::{Canvas, Color, FontMgr, Paint, PaintStyle, Path, Picture};

use crate::gpu::skia_primitives::{draw_bitmap_text_skia, TextDrawParams};
use crate::gpu::text_blob::{
    build_transient_text_blob_with_family, BaseTypefaceEntry, TypefaceResolveCtx,
};
use crate::text::{CosmicTextEngine, ShapedRuns, TextAlign};
use crate::text_cache::TextLayoutParams;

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
    fn default() -> Self {
        Self { font_size: 12.0, font_weight: 400, color: Rgba::BLACK, monospace: false }
    }
}

pub(crate) trait PluginTextDriver {
    fn measure_text(&self, text: &str, style: PluginTextStyle) -> (f32, f32);
    fn draw_text(&self, canvas: &Canvas, text: &str, x: f32, y: f32, style: PluginTextStyle);
}

pub(crate) struct PluginTextCtx<'a> {
    pub(crate) font_mgr: &'a FontMgr,
    pub(crate) text_engine: &'a CosmicTextEngine,
    pub(crate) base_typefaces: &'a mut SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>,
    pub(crate) shaped_scratch: &'a mut ShapedRuns,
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

/// Recording target handed to [`super::SkiaTableSystem::paint`]: a native Skia canvas in node-local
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
    param_overrides: &'a [NvParamOverride],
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

    /// Configures live sorted [`NvParamOverride`] records targeting this node.
    #[inline]
    pub fn with_param_overrides(mut self, overrides: &'a [NvParamOverride]) -> Self {
        self.param_overrides = overrides;
        self
    }

    #[inline]
    pub(crate) fn with_text_driver(
        canvas: &'a Canvas, width: f32, height: f32, inherited_text_color: Rgba, is_rtl: bool,
        is_dark_color_scheme: bool, text_driver: Option<&'a (dyn PluginTextDriver + 'a)>,
    ) -> Self {
        Self { canvas, width, height, inherited_text_color, is_rtl, is_dark_color_scheme, isolated: Cell::new(false), path_bytes: Cell::new(0), text_driver, param_overrides: &[] }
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
    /// Live sorted [`NvParamOverride`] records targeting this node (`&[]` when none).
    #[inline] pub fn param_overrides(&self) -> &'a [NvParamOverride] { self.param_overrides }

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
            static FB: RefCell<(FontMgr, SlabLru<cosmic_text::fontdb::ID, BaseTypefaceEntry, FastBuildHasher>, ShapedRuns)> =
                RefCell::new((FontMgr::new(), SlabLru::with_initial_capacity_and_hasher(32, 4 * 1024 * 1024, 8, FastBuildHasher), ShapedRuns::default()));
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
    sc: &mut ShapedRuns,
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
