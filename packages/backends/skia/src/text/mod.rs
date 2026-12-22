//! SkiaBackend focus/edit-host glue and re-exports of the shared Skia-free [`nativeview_text`]
//! shaping, measurement, and glyph-outline engine.

mod focus;
#[cfg(test)]
mod tests;

pub use nativeview_text::{
    bitmap_font, cache, fallback, family, font_source, glyph_outline_key, line_height_for,
    outline, paragraph, parse_font_weight, resolve_css_font_family,
    resolve_css_font_family_with_overrides, sanitize_font_weight, CosmicFontSource,
    CosmicTextEngine, FontFaceSource, GenericFamily, GenericFamilyOverrides, GlyphOutline,
    OutlineCommand, ParagraphGlyph, ShapedGlyph, ShapedParagraph, ShapedRuns, TextAlign,
    TextDecorStroke,
    TextLayoutParams, DEFAULT_FONT_SIZE, DEFAULT_FONT_WEIGHT, LINE_HEIGHT_MULTIPLIER,
};
