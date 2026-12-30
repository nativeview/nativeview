//! Vector document [`ReplaySink`](nativeview_compositor::ReplaySink) implementation over
//! [`CompositorScene`](nativeview_compositor::CompositorScene).

pub(crate) mod borders;
pub(crate) mod defs;
mod filter;
mod gradient;
mod mask;
pub(crate) mod primitives;
mod replay;
mod scope;
mod shadow;
mod sides;
pub(crate) mod text;
pub(crate) mod writer;

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_store::NodeStore;
use nativeview_tables::paint::{BackgroundFill, GradientStop};
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::CornerCurve;
use nativeview_text::CosmicTextEngine;

use crate::table_system::SvgTableRegistry;

use self::defs::DefRegistry;
use self::scope::ScopeStack;
use self::text::TextShapingCache;
use self::writer::write_vector_document_envelope;

/// Reusable document staging buffers held by [`crate::SvgBackend`] for zero-allocation warm
/// re-exports.
#[derive(Default)]
pub struct SvgDocumentBuffers {
    pub(crate) defs: DefRegistry,
    pub(crate) body: String,
    polygons: writer::PolygonCache,
    edges: Vec<sides::Edge>,
    pub(crate) scopes: ScopeStack,
    pub(crate) stop_scratch: Vec<GradientStop>,
    pub(crate) path_scratch_a: String,
    pub(crate) path_scratch_b: String,
    pub(crate) text_cache: TextShapingCache,
}

impl SvgDocumentBuffers {
    /// Creates an empty set of reusable export buffers.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Clears all staged content while preserving heap capacities and the shaped-text cache.
    pub fn clear(&mut self) {
        self.defs.clear();
        self.body.clear();
        self.polygons.rewind();
        self.scopes.clear();
        self.stop_scratch.clear();
        self.path_scratch_a.clear();
        self.path_scratch_b.clear();
    }

    /// Clears the cached shaped runs and paragraphs held across exports.
    pub fn clear_text_cache(&mut self) {
        self.text_cache.clear();
    }

    /// Sets an XML-safe identifier prefix prepended to every `<defs>` ID in subsequent exports.
    pub fn set_id_prefix(&mut self, prefix: &str) {
        self.defs.set_id_prefix(prefix);
    }

    /// Assembles the standalone `<svg ...>...</svg>` document into `out` (appending to `out`).
    pub fn finish_into(
        &mut self,
        width: f32,
        height: f32,
        clear_color: Option<ColorRgba>,
        xml_declaration: bool,
        out: &mut String,
    ) {
        self.scopes.close_all(&mut self.defs, &mut self.body);
        write_vector_document_envelope(
            width,
            height,
            clear_color,
            xml_declaration,
            self.defs.as_str(),
            |out| self.scopes.filters.write_body(out, &self.body),
            out,
        );
    }
}

type PluginCtx<'a> = (&'a NodeStore, &'a SvgTableRegistry);

/// [`ReplaySink`](nativeview_compositor::ReplaySink) translating every
/// [`CompositorScene`](nativeview_compositor::CompositorScene) layer scope and
/// [`LocalPaintOp`](nativeview_compositor::LocalPaintOp) into deduplicated SVG markup inside
/// [`SvgDocumentBuffers`].
pub struct SvgReplaySink<'a> {
    bufs: &'a mut SvgDocumentBuffers,
    scale: f32,
    plugins: Option<PluginCtx<'a>>,
    text_engine: Option<&'a CosmicTextEngine>,
}

impl<'a> SvgReplaySink<'a> {
    /// Creates a replay sink writing into `bufs` without plugin dispatch or system text shaping.
    pub fn new(bufs: &'a mut SvgDocumentBuffers, scale: f32) -> Self {
        Self {
            bufs,
            scale: nativeview_layout::sanitize_scale_factor(scale),
            plugins: None,
            text_engine: None,
        }
    }

    /// Creates a replay sink writing into `bufs` with [`SvgTableRegistry`] plugin dispatch.
    pub fn with_plugins(
        bufs: &'a mut SvgDocumentBuffers,
        scale: f32,
        store: &'a NodeStore,
        registry: &'a SvgTableRegistry,
    ) -> Self {
        Self { plugins: Some((store, registry)), ..Self::new(bufs, scale) }
    }

    /// Attaches a [`CosmicTextEngine`] used to shape and outline `DrawText` and `DrawParagraph`.
    #[inline]
    pub fn with_text_engine(mut self, engine: &'a CosmicTextEngine) -> Self {
        self.text_engine = Some(engine);
        self
    }

    #[inline]
    fn pop_scope(&mut self) {
        self.bufs.scopes.pop(&mut self.bufs.defs, &mut self.bufs.body);
    }

    fn flush_pending(&mut self) {
        let b = &mut *self.bufs;
        b.scopes.flush(&mut b.defs, &mut b.stop_scratch, &mut b.body, &mut b.polygons);
    }

    #[inline]
    fn flush_scopes(&mut self, bounds: LayoutRect) {
        self.flush_pending();
        self.bufs.scopes.filters.include(writer::sanitize_rect(bounds));
    }

    #[inline]
    fn flush_scopes_for_shape(
        &mut self,
        rect: LayoutRect,
        shape: &BoxShape,
        inset_px: f32,
        extra_pad: f32,
    ) {
        self.flush_pending();
        if self.bufs.scopes.filters.is_active()
            && let Some(bounds) = self.bufs.polygons.contour(rect, shape, inset_px).bounds()
        {
            let bounds = if extra_pad > 0.0 { filter::expanded(bounds, extra_pad) } else { bounds };
            self.bufs.scopes.filters.include(writer::sanitize_rect(bounds));
        }
    }

    fn paint_fill_rrect(
        &mut self,
        rect: LayoutRect,
        radius: f32,
        color: ColorRgba,
        curve: CornerCurve,
    ) {
        if !rect.is_finite_non_empty() || color.a == 0 {
            return;
        }
        self.flush_scopes(rect);
        primitives::paint_fill_rrect(&mut self.bufs.body, rect, radius, color, curve);
    }

    fn paint_fill_shape(&mut self, rect: LayoutRect, shape: &BoxShape, fill: &BackgroundFill) {
        if !rect.is_finite_non_empty() || shape.is_none() { return; }
        self.flush_pending();
        let path = self.bufs.polygons.contour(rect, shape, 0.0);
        if self.bufs.scopes.filters.is_active() && let Some(bounds) = path.bounds() {
            self.bufs.scopes.filters.include(writer::sanitize_rect(bounds));
        }
        primitives::paint_fill_shape(&mut self.bufs.defs, &mut self.bufs.stop_scratch, &mut self.bufs.body, path, fill);
    }
}
