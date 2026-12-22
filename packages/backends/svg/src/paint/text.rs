//! Text and rich paragraph vector-outline emission seam.
//!
//! Every rendered glyph is emitted as a deduplicated `<path id="pN"/>` inside `<defs>` and placed
//! with `<use href="#pN" .../>` so exported documents contain zero `<text>` elements and never
//! depend on viewer-installed system fonts.
//!
//! Full shaped glyph outlines integrate with the shared `cosmic-text` engine crate once available.

use nativeview_abi::ColorRgba;
use nativeview_compositor::SceneParagraph;
use nativeview_engine::LayoutRect;
use nativeview_tables::tables::TextAlign;

use super::defs::DefRegistry;

/// Emits a plain single-run string at `rect` as vector glyph outlines.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_plain_text(
    _defs: &mut DefRegistry,
    _body: &mut String,
    _rect: LayoutRect,
    _text: &str,
    _font_size: f32,
    _font_weight: u16,
    _text_align: TextAlign,
    _color: ColorRgba,
) {
    // Wired to the shared `nativeview-text` glyph-outline engine once D1 lands on `origin/main`.
}

/// Emits a rich multi-run [`SceneParagraph`] at `rect` (backgrounds, vector glyph outlines, and
/// text decorations).
pub(crate) fn paint_paragraph(
    _defs: &mut DefRegistry,
    _body: &mut String,
    _rect: LayoutRect,
    _para: &SceneParagraph,
) {
    // Wired to the shared `nativeview-text` glyph-outline engine once D1 lands on `origin/main`.
}
