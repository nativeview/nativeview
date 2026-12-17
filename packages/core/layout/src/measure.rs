//! Pluggable text measurement (`TextMeasurer`), the inherited [`TextStyle`] every measurer
//! receives, and the deterministic cross-platform `HeuristicTextMeasurer` fallback used by every
//! layout engine.

use std::sync::Arc;

use nativeview_abi::{NvTextParagraphView, xxh64};
use nativeview_store::{Length, NodeId, NodeStore, ResourceId, Rgba, StrSpan};
use nativeview_tables::tables::{
    FontStyle, OverflowWrap, TextAlign, TextDecoration, TextTransform, Typography, VerticalAlign,
    WhiteSpace, WordBreak,
};

use crate::paragraph::marker::ResolvedListStyle;
use crate::paragraph::measure::{
    default_measure_paragraph, heuristic_hit_test_paragraph, heuristic_measure_paragraph,
    heuristic_paragraph_run_bounds,
};
use crate::text_metrics::{
    CaretRect, TextHitPosition, TextMetrics, default_measure_metrics, heuristic_caret_rect,
    heuristic_hit_test_offset,
};

/// Fully resolved, inherited typography of one node: everything a host needs to measure text
/// exactly as it paints it. `F` is the family: a [`ResolvedFamily`] into the store while layout
/// keeps it per node ([`ResolvedTextStyle`]), a borrowed `&str` when handed to a [`TextMeasurer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle<F> {
    /// Effective foreground text color.
    pub color: Rgba,
    /// CSS font-family list as authored; empty = the host's default UI font.
    pub font_family: F,
    /// Logical points, finite and `>= 0`.
    pub font_size: f32,
    /// CSS weight (`100..=900` once a host clamps it).
    pub font_weight: u16,
    /// Font slant (`Normal` or `Italic`).
    pub font_style: FontStyle,
    /// Extra advance after every character, logical points.
    pub letter_spacing: f32,
    /// Points = absolute; percent = unit-less multiplier × 100 of `font_size`; auto = `normal`.
    pub line_height: Length,
    /// CSS `white-space` wrapping and collapsing mode.
    pub white_space: WhiteSpace,
    /// CSS `word-break` line-breaking mode.
    pub word_break: WordBreak,
    /// CSS `overflow-wrap` fallback wrapping mode.
    pub overflow_wrap: OverflowWrap,
    /// Horizontal paragraph text alignment.
    pub text_align: TextAlign,
    /// Text decoration flags (underline, line-through, etc.).
    pub text_decoration: TextDecoration,
    /// Text case transformation (`None`, `Uppercase`, `Lowercase`, `Capitalize`).
    pub text_transform: TextTransform,
    /// Inline vertical alignment relative to the line box.
    pub vertical_align: VerticalAlign,
    /// Maximum painted lines (`0` = unlimited); measured height never exceeds them.
    pub max_lines: u32,
    /// Inherited OpenType variable-font axis resource id (`nv.res.font_variations`, `NONE` = normal).
    pub font_variations: ResourceId,
    /// Inherited list marker style (only list marker nodes read it).
    pub list: ResolvedListStyle,
}

/// A node's resolved font family: where it lives in the store plus the `xxh64` of its text.
/// Equality is by content hash alone, so an in-place `StrArena` replace that keeps the span
/// (`"Arial"` → `"Inter"`) still compares unequal, while the same family at another span does not.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResolvedFamily {
    /// Span pointing to the font-family string inside `NodeStore::text_slab()`.
    pub span: StrSpan,
    /// `xxh64` content hash of the font-family string (`0` for the empty default family).
    pub hash: u64,
}

impl ResolvedFamily {
    /// The family `span` of `store`, hashed now (`0` for the empty default family).
    #[inline]
    pub fn new(store: &NodeStore, span: StrSpan) -> Self {
        let text = store.text(span);
        Self { span, hash: if text.is_empty() { 0 } else { xxh64(text.as_bytes(), 0) } }
    }
}

impl PartialEq for ResolvedFamily {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash
    }
}

/// Inherited typography kept per node during a layout pass.
pub type ResolvedTextStyle = TextStyle<ResolvedFamily>;

impl<F: Default> Default for TextStyle<F> {
    fn default() -> Self {
        Self {
            color: Rgba::BLACK,
            font_family: F::default(),
            font_size: HeuristicTextMeasurer::DEFAULT_FONT_SIZE,
            font_weight: 400,
            font_style: FontStyle::Normal,
            letter_spacing: 0.0,
            line_height: Length::AUTO,
            white_space: WhiteSpace::Normal,
            word_break: WordBreak::Normal,
            overflow_wrap: OverflowWrap::Normal,
            text_align: TextAlign::Start,
            text_decoration: TextDecoration::EMPTY,
            text_transform: TextTransform::None,
            vertical_align: VerticalAlign::Baseline,
            max_lines: 0,
            font_variations: ResourceId::NONE,
            list: ResolvedListStyle::default(),
        }
    }
}

impl<F> TextStyle<F> {
    /// The same style with the family mapped to another representation.
    #[inline]
    pub fn map_family<'s, G>(&'s self, f: impl FnOnce(&'s F) -> G) -> TextStyle<G> {
        TextStyle {
            color: self.color,
            font_family: f(&self.font_family),
            font_size: self.font_size,
            font_weight: self.font_weight,
            font_style: self.font_style,
            letter_spacing: self.letter_spacing,
            line_height: self.line_height,
            white_space: self.white_space,
            word_break: self.word_break,
            overflow_wrap: self.overflow_wrap,
            text_align: self.text_align,
            text_decoration: self.text_decoration,
            text_transform: self.text_transform,
            vertical_align: self.vertical_align,
            max_lines: self.max_lines,
            font_variations: self.font_variations,
            list: self.list,
        }
    }

    /// `false` for `white-space: nowrap | pre`: lines break only at `\n`, never at `max_width`.
    #[inline]
    pub fn wraps(&self) -> bool {
        !matches!(self.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre)
    }

    /// The line height in points, `None` for `normal` (the font's own metrics).
    #[inline]
    pub fn line_height_points(&self) -> Option<f32> {
        let lh = if self.line_height.is_percent() {
            self.line_height.value() * self.font_size / 100.0
        } else {
            self.line_height.resolve(self.font_size)?
        };
        (lh.is_finite() && lh > 0.0).then_some(lh)
    }
}

impl<F: PartialEq> TextStyle<F> {
    /// `true` when both styles measure identically: every field except paint-only `color`,
    /// floats compared by bits (so `NaN` never forces endless re-measurement).
    #[inline]
    pub fn measure_eq(&self, other: &Self) -> bool {
        self.font_family == other.font_family
            && self.font_size.to_bits() == other.font_size.to_bits()
            && self.font_weight == other.font_weight
            && self.font_style == other.font_style
            && self.letter_spacing.to_bits() == other.letter_spacing.to_bits()
            && self.line_height == other.line_height
            && self.white_space == other.white_space
            && self.word_break == other.word_break
            && self.overflow_wrap == other.overflow_wrap
            && self.text_transform == other.text_transform
            && self.vertical_align == other.vertical_align
            && self.max_lines == other.max_lines
            && self.font_variations == other.font_variations
            && self.list.measure_eq(&other.list)
    }

    /// `true` when all typography fields (including paint-only `color`, `text_align`,
    /// `text_decoration`) match bitwise.
    #[inline]
    pub fn style_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
            && self.color == other.color
            && self.text_align == other.text_align
            && self.text_decoration == other.text_decoration
            && self.list.color == other.list.color
    }
}

impl<F: AsRef<str>> TextStyle<F> {
    /// The measurer view of an owned-family style.
    #[inline]
    pub fn borrowed(&self) -> TextStyle<&str> {
        self.map_family(AsRef::as_ref)
    }
}

impl TextStyle<&str> {
    /// Default typography at `font_size` (the host's default family).
    pub fn sized(font_size: f32) -> Self {
        Self {
            font_size,
            ..Self::default()
        }
    }
}

impl ResolvedTextStyle {
    /// The measurer view of this style, its family read from `store`.
    #[inline]
    pub fn in_store<'a>(&self, store: &'a NodeStore) -> TextStyle<&'a str> {
        self.map_family(|family| store.text(family.span))
    }
}

/// Resolves one node's inherited [`ResolvedTextStyle`] from its parent's resolved typography and
/// any explicit fields on `id`'s [`Typography`] row. Shared by every layout engine so invalid
/// (`< 0` or non-finite) sizes and spacings fall back identically across Taffy and Yoga.
#[inline]
pub fn resolve_inherited_text(
    store: &NodeStore,
    id: NodeId,
    mut parent: ResolvedTextStyle,
) -> ResolvedTextStyle {
    let Some(t) = store.try_row::<Typography>(id) else {
        return parent;
    };
    if t.is_color_explicit() {
        parent.color = store
            .semantic_color_bindings(id)
            .and_then(|b| store.resolve_semantic_color(id, b.text_color))
            .map(nativeview_store::Rgba::from)
            .unwrap_or_else(|| t.color());
    }
    let fs = t.font_size();
    if t.is_font_size_explicit() && fs.is_finite() && fs >= 0.0 {
        parent.font_size = fs;
    }
    if t.is_font_weight_explicit() {
        parent.font_weight = t.font_weight();
    }
    let lh = t.line_height();
    // `NaN` / `inf` / negative heights are invalid CSS: keep the inherited value.
    if t.is_line_height_explicit() && (lh.is_auto() || (lh.value().is_finite() && lh.value() >= 0.0)) {
        parent.line_height = lh;
    }
    let ls = t.letter_spacing();
    if t.is_letter_spacing_explicit() && ls.is_finite() {
        parent.letter_spacing = ls;
    }
    if t.is_font_family_explicit() {
        parent.font_family = ResolvedFamily::new(store, t.font_family_span());
    }
    if t.is_max_lines_explicit() {
        parent.max_lines = t.max_lines().map_or(0, |n| u32::from(n.get()));
    }
    if t.is_font_style_explicit() {
        parent.font_style = t.font_style();
    }
    if t.is_white_space_explicit() {
        parent.white_space = t.white_space();
    }
    if t.is_word_break_explicit() {
        parent.word_break = t.word_break();
    }
    if t.is_overflow_wrap_explicit() {
        parent.overflow_wrap = t.overflow_wrap();
    }
    if t.is_text_align_explicit() {
        parent.text_align = t.text_align();
    }
    if t.is_text_decoration_explicit() {
        parent.text_decoration = t.text_decoration();
    }
    if t.is_text_transform_explicit() {
        parent.text_transform = t.text_transform();
    }
    if t.is_vertical_align_explicit() {
        parent.vertical_align = t.vertical_align();
    }
    if t.is_font_variations_explicit() {
        parent.font_variations = t.font_variations();
    }
    parent.list.inherit(store, &t);
    parent
}

/// Pluggable text & multi-run paragraph measurement / baseline / caret / hit-test provider used by
/// layout engines and text editors.
pub trait TextMeasurer: Send + Sync {
    /// Returns `Some((cell_width, cell_height))` when this measurer lays out text on a discrete
    /// terminal cell grid (e.g. `CellTextMeasurer`), or `None` for continuous pixel measurers.
    #[inline]
    fn cell_grid_size(&self) -> Option<(f32, f32)> {
        None
    }

    /// Measures single-run `text` with resolved typography under an optional `max_width`
    /// constraint (`Some(0.0)` is a min-content probe). Returns `(width, height)` in logical
    /// points.
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32);

    /// Measures single-run `text` and returns full box dimensions plus first/last baselines and
    /// visual line count. Defaults to deriving deterministic baseline metrics from [`Self::measure`].
    fn measure_metrics(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> TextMetrics {
        default_measure_metrics(self, text, style, max_width)
    }

    /// Computes the local-space caret rectangle for UTF-8 `byte_offset` inside `text` laid out
    /// under `style` and `max_width`.
    fn caret_rect(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        byte_offset: usize,
    ) -> CaretRect {
        heuristic_caret_rect(text, style, max_width, byte_offset)
    }

    /// Hit-tests local `(local_x, local_y)` inside `text` laid out under `style` and `max_width`,
    /// returning the nearest valid UTF-8 character boundary.
    fn hit_test_offset(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        local_x: f32,
        local_y: f32,
    ) -> TextHitPosition {
        heuristic_hit_test_offset(text, style, max_width, local_x, local_y)
    }

    /// Measures a compiled multi-run paragraph (`NvTextParagraphView`) under optional `max_width`.
    fn measure_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        default_measure_paragraph(self, paragraph, max_width)
    }

    /// Measures `paragraph` with an optional precomputed `layout_hash` (e.g. from
    /// [`crate::ParagraphStore::layout_hash`]) so caching measurers can key lookups in O(1).
    #[inline]
    fn measure_paragraph_keyed(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
        _layout_hash: Option<u64>,
    ) -> (f32, f32) {
        self.measure_paragraph(paragraph, max_width)
    }

    /// Clears any internal measurement cache (e.g. when viewport DPR / font metrics change).
    #[inline]
    fn clear_cache(&self) {}

    /// Hit-tests content-box local `(local_x, local_y)` inside a paragraph laid out to
    /// `box_width`, returning the hit run's owning `NodeId` (`None` on trailing whitespace/miss).
    fn hit_test_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        box_width: f32,
        local_x: f32,
        local_y: f32,
    ) -> Option<NodeId> {
        heuristic_hit_test_paragraph(paragraph, box_width, local_x, local_y)
    }

    /// Computes the content-box local union bounding rectangle `(x, y, width, height)` of all
    /// visible runs belonging to inline `target` (or its inline descendants) inside `paragraph`.
    fn paragraph_run_bounds(
        &self,
        paragraph: &NvTextParagraphView,
        box_width: f32,
        target: NodeId,
        store: &NodeStore,
    ) -> Option<(f32, f32, f32, f32)> {
        heuristic_paragraph_run_bounds(paragraph, box_width, target, store)
    }

    /// Moves UTF-8 `caret` visually by `delta` grapheme steps (`-1` left, `+1` right) in single-line
    /// `text` styled with `style`.
    ///
    /// Defaults to logical UAX #29 grapheme stepping; BiDi-aware engines (such as
    /// `CosmicTextEngine`) override this to preserve visual cursor order across mixed LTR/RTL runs.
    fn move_caret_visual(
        &self,
        text: &str,
        _style: &TextStyle<&str>,
        caret: usize,
        delta: i32,
    ) -> usize {
        let mut pos = nativeview_engine::editing::clamp_grapheme_boundary(text, caret);
        if delta < 0 {
            for _ in 0..delta.unsigned_abs() {
                let prev = nativeview_engine::editing::prev_grapheme_boundary(text, pos);
                if prev == pos {
                    break;
                }
                pos = prev;
            }
        } else if delta > 0 {
            for _ in 0..delta as u32 {
                let next = nativeview_engine::editing::next_grapheme_boundary(text, pos);
                if next == pos {
                    break;
                }
                pos = next;
            }
        }
        pos
    }
}


/// Default deterministic text measurer matching NV's cross-platform heuristic
/// (`font_size * 0.58 + letter_spacing` per character, `font_size * 1.35` `normal` line height),
/// with explicit `\n` line breaks, `max_width` wrapping (none for `nowrap` / `pre`), explicit
/// line heights, and `max_lines`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeuristicTextMeasurer;

impl HeuristicTextMeasurer {
    /// Approximate average glyph advance as a multiple of `font_size` (`0.58`).
    pub const CHAR_WIDTH_FACTOR: f32 = 0.58;
    /// Default `line-height: normal` multiplier relative to `font_size` (`1.35`).
    pub const LINE_HEIGHT_FACTOR: f32 = 1.35;
    /// Fallback font size in logical points when `font_size` is non-finite or non-positive (`16.0`).
    pub const DEFAULT_FONT_SIZE: f32 = 16.0;
}

impl TextMeasurer for HeuristicTextMeasurer {
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        if text.is_empty() || style.font_size == 0.0 {
            return (0.0, 0.0);
        }
        let fs = if style.font_size.is_finite() && style.font_size > 0.0 {
            style.font_size
        } else {
            Self::DEFAULT_FONT_SIZE
        };
        let sized = TextStyle { font_size: fs, ..*style };
        let char_w = (fs * Self::CHAR_WIDTH_FACTOR + style.letter_spacing).max(0.0);
        let line_h = sized.line_height_points().unwrap_or(fs * Self::LINE_HEIGHT_FACTOR);
        let height = |lines: f32| {
            let lines = lines.max(1.0);
            let capped = if style.max_lines > 0 { lines.min(style.max_lines as f32) } else { lines };
            capped * line_h
        };
        let text_cow = style.text_transform.apply_cow(text);
        let text = text_cow.as_ref();
        let line_widths = || text.split('\n').map(|line| line.chars().count() as f32 * char_w);

        match max_width.filter(|_| style.wraps()) {
            Some(mw) if !mw.is_finite() || mw <= 0.0 => {
                // Min-content probe (e.g. Yoga `AtMost 0` or Taffy `MinContent`).
                (0.0, height(text.split('\n').count() as f32))
            }
            Some(mw) => {
                // Allow a few-ULP float32 tolerance (~1e-5 relative/absolute) so padding+border
                // add/sub round-trips (e.g. `(6.38_f32 + 18.0) - 18.0 = 6.3799992 < 6.3800001`)
                // do not spuriously wrap an exact-fit single line onto two lines.
                let wrap_eps = (mw * 1e-5).max(1e-5);
                let (mut max_line_w, mut total_lines) = (0.0f32, 0.0f32);
                for raw_w in line_widths() {
                    if raw_w > mw + wrap_eps {
                        max_line_w = max_line_w.max(mw);
                        total_lines += ((raw_w - wrap_eps) / mw).ceil().max(1.0);
                    } else {
                        max_line_w = max_line_w.max(raw_w);
                        total_lines += 1.0;
                    }
                }
                (max_line_w.max(1.0).min(mw), height(total_lines))
            }
            None => {
                let (max_line_w, lines) =
                    line_widths().fold((0.0f32, 0.0f32), |(w, n), lw| (w.max(lw), n + 1.0));
                (max_line_w.max(1.0), height(lines))
            }
        }
    }

    fn measure_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        heuristic_measure_paragraph(paragraph, max_width)
    }

    fn hit_test_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        box_width: f32,
        local_x: f32,
        local_y: f32,
    ) -> Option<NodeId> {
        heuristic_hit_test_paragraph(paragraph, box_width, local_x, local_y)
    }

    /// Computes the content-box local union bounding rectangle `(x, y, width, height)` of all
    /// visible runs belonging to inline `target` (or its inline descendants) inside `paragraph`.
    fn paragraph_run_bounds(
        &self,
        paragraph: &NvTextParagraphView,
        box_width: f32,
        target: NodeId,
        store: &NodeStore,
    ) -> Option<(f32, f32, f32, f32)> {
        heuristic_paragraph_run_bounds(paragraph, box_width, target, store)
    }
}

impl<F> TextMeasurer for F
where
    F: Fn(&str, &TextStyle<&str>, Option<f32>) -> (f32, f32) + Send + Sync,
{
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        (self)(text, style, max_width)
    }
}

impl<T: TextMeasurer + ?Sized> TextMeasurer for Arc<T> {
    fn measure(&self, text: &str, style: &TextStyle<&str>, max_width: Option<f32>) -> (f32, f32) {
        (**self).measure(text, style, max_width)
    }

    fn measure_metrics(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> TextMetrics {
        (**self).measure_metrics(text, style, max_width)
    }

    fn caret_rect(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        byte_offset: usize,
    ) -> CaretRect {
        (**self).caret_rect(text, style, max_width, byte_offset)
    }

    fn hit_test_offset(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
        local_x: f32,
        local_y: f32,
    ) -> TextHitPosition {
        (**self).hit_test_offset(text, style, max_width, local_x, local_y)
    }

    fn measure_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        (**self).measure_paragraph(paragraph, max_width)
    }

    #[inline]
    fn measure_paragraph_keyed(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
        layout_hash: Option<u64>,
    ) -> (f32, f32) {
        (**self).measure_paragraph_keyed(paragraph, max_width, layout_hash)
    }

    #[inline]
    fn clear_cache(&self) {
        (**self).clear_cache();
    }

    fn hit_test_paragraph(
        &self,
        paragraph: &NvTextParagraphView,
        box_width: f32,
        local_x: f32,
        local_y: f32,
    ) -> Option<NodeId> {
        (**self).hit_test_paragraph(paragraph, box_width, local_x, local_y)
    }

    fn paragraph_run_bounds(
        &self,
        paragraph: &NvTextParagraphView,
        box_width: f32,
        target: NodeId,
        store: &NodeStore,
    ) -> Option<(f32, f32, f32, f32)> {
        (**self).paragraph_run_bounds(paragraph, box_width, target, store)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sized(fs: f32) -> TextStyle<&'static str> {
        TextStyle::sized(fs)
    }

    #[test]
    fn heuristic_text_measurer_matches_single_line_and_wraps() {
        let m = HeuristicTextMeasurer;

        // Empty text produces zero size.
        assert_eq!(m.measure("", &sized(16.0), None), (0.0, 0.0));

        // Single-line unconstrained matches font_size * 0.58 and font_size * 1.35.
        let (w, h) = m.measure("Hello World", &sized(20.0), None);
        assert!((w - 11.0 * 20.0 * 0.58).abs() < 1e-4);
        assert!((h - 20.0 * 1.35).abs() < 1e-4);

        // Wrapping under max_width increases line count proportionally.
        let (ww, wh) = m.measure("01234567890123456789", &sized(20.0), Some(100.0));
        assert!((ww - 100.0).abs() < 1e-4);
        // 20 * 11.6 = 232px -> ceil(232 / 100) = 3 lines
        assert!((wh - 3.0 * 20.0 * 1.35).abs() < 1e-4);

        // Explicit newline increases line count.
        let (nw, nh) = m.measure("Line 1\nLine 2", &sized(16.0), None);
        assert!((nw - 6.0 * 16.0 * 0.58).abs() < 1e-4);
        assert!((nh - 2.0 * 16.0 * 1.35).abs() < 1e-4);

        // Float32 padding+border round-trip (`(w + 18.0) - 18.0` losing 1 ULP) must not
        // spuriously wrap a single-line string onto two lines.
        let (single_w, single_h) = m.measure("8", &sized(11.0), None);
        let round_trip_mw = (single_w + 18.0_f32) - 18.0_f32;
        assert_eq!(m.measure("8", &sized(11.0), Some(round_trip_mw)).1, single_h);

        // Closure blanket impl & Arc<dyn TextMeasurer> work identically.
        let custom: Arc<dyn TextMeasurer> =
            Arc::new(|text: &str, s: &TextStyle<&str>, _mw: Option<f32>| {
                (text.len() as f32 * s.font_size, s.font_size * 2.0)
            });
        assert_eq!(custom.measure("abc", &sized(10.0), None), (30.0, 20.0));
    }

    #[test]
    fn heuristic_text_measurer_honours_the_resolved_typography() {
        let m = HeuristicTextMeasurer;
        let text = "0123456789";
        let base = m.measure(text, &sized(20.0), None);

        // Letter spacing widens every character.
        let spaced = TextStyle { letter_spacing: 2.0, ..sized(20.0) };
        assert!((m.measure(text, &spaced, None).0 - (base.0 + 10.0 * 2.0)).abs() < 1e-3);

        // `nowrap` / `pre` ignore the width constraint (also the min-content probe).
        for ws in [WhiteSpace::NoWrap, WhiteSpace::Pre] {
            let s = TextStyle { white_space: ws, ..sized(20.0) };
            assert_eq!(m.measure(text, &s, Some(50.0)), base, "{ws:?}");
            assert_eq!(m.measure(text, &s, Some(0.0)), base, "{ws:?}");
        }
        let pre_wrap = TextStyle { white_space: WhiteSpace::PreWrap, ..sized(20.0) };
        assert!(m.measure(text, &pre_wrap, Some(50.0)).1 > base.1);

        // Line heights: points are absolute, percent is a multiplier of the font size.
        let points = TextStyle { line_height: Length::points(30.0), ..sized(20.0) };
        assert_eq!(m.measure("a\nb", &points, None).1, 60.0);
        let percent = TextStyle { line_height: Length::percent(150.0), ..sized(20.0) };
        assert_eq!(m.measure("a\nb", &percent, None).1, 60.0);
        assert_eq!(percent.line_height_points(), Some(30.0));
        assert_eq!(sized(20.0).line_height_points(), None);

        // `max_lines` caps wrapped and explicit lines.
        let two = TextStyle { max_lines: 2, ..points };
        assert_eq!(m.measure(text, &two, Some(20.0)).1, 60.0);
        assert_eq!(m.measure("a\nb\nc\nd", &two, None).1, 60.0);
    }

    #[test]
    fn resolution_sanitizes_line_height_and_hashes_the_family() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let [parent, nan, negative, family] = [(); 4].map(|_| tx.create());
        tx.edit::<Typography>(parent).line_height(Length::points(18.0)).font_family("Inter");
        // Raw `NaN` points bits (tag `00`): no constructor produces them, a wire frame can.
        tx.edit::<Typography>(nan)
            .line_height(Length(f32::NAN.to_bits() & !0b11));
        tx.edit::<Typography>(negative).line_height(Length::points(-4.0));
        tx.edit::<Typography>(family).font_family("Arial");
        tx.commit_into(&mut nativeview_store::ChangeSet::default());
        let p = resolve_inherited_text(&store, parent, ResolvedTextStyle::default());
        for child in [nan, negative] {
            let r = resolve_inherited_text(&store, child, p);
            assert_eq!(r.line_height, Length::points(18.0), "invalid heights inherit");
            assert!(r.measure_eq(&r), "bitwise float equality is reflexive");
        }
        let inter = p.font_family;
        assert_eq!(inter.hash, xxh64(b"Inter", 0));
        let arial = resolve_inherited_text(&store, family, p);
        assert!(!arial.measure_eq(&p), "same-length families differ by content");
        assert!(arial.measure_eq(&TextStyle { color: Rgba::WHITE, ..arial }), "color is paint-only");
        assert_eq!(ResolvedTextStyle::default().font_family.hash, 0);
    }
}
