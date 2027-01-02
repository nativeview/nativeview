//! Pluggable text measurement (`TextMeasurer`), the inherited [`TextStyle`] every measurer
//! receives, and the deterministic cross-platform `HeuristicTextMeasurer` fallback used by every
//! layout engine.

use std::sync::Arc;

use nativeview_abi::NvTextParagraphView;
use nativeview_store::{Length, NodeId, NodeStore, ResourceId, Rgba};
use nativeview_tables::tables::{
    FontStyle, OverflowWrap, TextAlign, TextDecoration, TextDecorationStyle, TextOverflow,
    TextTransform, TextWrap, WhiteSpace, WordBreak,
};

use crate::paragraph::marker::ResolvedListStyle;
use crate::paragraph::measure::{
    default_measure_paragraph, default_paragraph_first_baseline, heuristic_hit_test_paragraph,
    heuristic_layout_paragraph_placeholders, heuristic_measure_paragraph,
    heuristic_paragraph_run_bounds,
};
use crate::text_layout::{StyledRange, TextLayout};
use crate::text_metrics::{
    CaretRect, TextHitPosition, TextMetrics, default_measure_metrics, heuristic_caret_rect,
    heuristic_hit_test_offset,
};

/// Fully resolved, inherited typography of one node: everything a host needs to measure text
/// exactly as it paints it. `F` is the family: a [`ResourceId`] (`nv.res.text`) while layout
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
    /// CSS `text-wrap` line-wrapping algorithm (`Wrap`, `NoWrap`, `Balance`, `Pretty`).
    pub text_wrap: TextWrap,
    /// CSS `word-break` line-breaking mode.
    pub word_break: WordBreak,
    /// CSS `overflow-wrap` fallback wrapping mode.
    pub overflow_wrap: OverflowWrap,
    /// Horizontal paragraph text alignment.
    pub text_align: TextAlign,
    /// Text decoration flags (underline, line-through, etc.).
    pub text_decoration: TextDecoration,
    /// Decoration line stroke pattern (`Solid`, `Double`, `Dotted`, `Dashed`, `Wavy`).
    pub text_decoration_style: TextDecorationStyle,
    /// Color of the decoration lines (`None` = `color`).
    pub text_decoration_color: Option<Rgba>,
    /// Thickness of the decoration lines (`auto` = the host's own).
    pub text_decoration_thickness: Length,
    /// Distance from the baseline to the top edge of the underline (`auto` = the host's own).
    pub text_underline_offset: Length,
    /// Text case transformation (`None`, `Uppercase`, `Lowercase`, `Capitalize`).
    pub text_transform: TextTransform,
    /// Maximum painted lines (`0` = unlimited); measured height never exceeds them.
    pub max_lines: u32,
    /// Inherited OpenType variable-font axis resource id (`nv.res.font_variations`, `NONE` = normal).
    pub font_variations: ResourceId,
    /// Inherited OpenType feature resource id (`nv.res.font_features`, `NONE` = normal).
    pub font_features: ResourceId,
    /// Accumulated `vertical-align: super | sub` baseline shift in points (positive raises).
    pub baseline_shift: f32,
    /// Inherited list marker style (only list marker nodes read it).
    pub list: ResolvedListStyle,
    /// Inherited mark at the `max_lines` cut (only paragraph roots read it).
    pub text_overflow: ResolvedTextOverflow,
}

/// A node's resolved inherited `text-overflow`: the mode plus its token string resource.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ResolvedTextOverflow {
    /// What marks the cut.
    pub mode: TextOverflow,
    /// The [`nativeview_store::TextRes`] resource [`TextOverflow::Token`] draws (`ResourceId::NONE` = empty).
    pub token: ResourceId,
}

/// Inherited typography kept per node during a layout pass (`font_family` is a `nv.res.text`
/// [`ResourceId`], `NONE` = host default).
pub type ResolvedTextStyle = TextStyle<ResourceId>;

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
            text_wrap: TextWrap::Wrap,
            word_break: WordBreak::Normal,
            overflow_wrap: OverflowWrap::Normal,
            text_align: TextAlign::Start,
            text_decoration: TextDecoration::EMPTY,
            text_decoration_style: TextDecorationStyle::Solid,
            text_decoration_color: None,
            text_decoration_thickness: Length::AUTO,
            text_underline_offset: Length::AUTO,
            text_transform: TextTransform::None,
            max_lines: 0,
            font_variations: ResourceId::NONE,
            font_features: ResourceId::NONE,
            baseline_shift: 0.0,
            list: ResolvedListStyle::default(),
            text_overflow: ResolvedTextOverflow::default(),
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
            text_wrap: self.text_wrap,
            word_break: self.word_break,
            overflow_wrap: self.overflow_wrap,
            text_align: self.text_align,
            text_decoration: self.text_decoration,
            text_decoration_style: self.text_decoration_style,
            text_decoration_color: self.text_decoration_color,
            text_decoration_thickness: self.text_decoration_thickness,
            text_underline_offset: self.text_underline_offset,
            text_transform: self.text_transform,
            max_lines: self.max_lines,
            font_variations: self.font_variations,
            font_features: self.font_features,
            baseline_shift: self.baseline_shift,
            list: self.list,
            text_overflow: self.text_overflow,
        }
    }

    /// `false` for `white-space: nowrap | pre` or `text-wrap: nowrap`: lines break only at `\n`.
    #[inline]
    pub fn wraps(&self) -> bool {
        self.text_wrap != TextWrap::NoWrap
            && !matches!(self.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre)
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
            && self.text_wrap == other.text_wrap
            && self.word_break == other.word_break
            && self.overflow_wrap == other.overflow_wrap
            && self.text_transform == other.text_transform
            && self.max_lines == other.max_lines
            && self.font_variations == other.font_variations
            && self.font_features == other.font_features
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
            && self.text_decoration_style == other.text_decoration_style
            && self.text_decoration_color == other.text_decoration_color
            && self.text_decoration_thickness == other.text_decoration_thickness
            && self.text_underline_offset == other.text_underline_offset
            && self.baseline_shift.to_bits() == other.baseline_shift.to_bits()
            && self.list.color == other.list.color
            && self.text_overflow == other.text_overflow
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
    /// The measurer view of this style, its family read zero-copy from `store`.
    #[inline]
    pub fn in_store<'a>(&self, store: &'a NodeStore) -> TextStyle<&'a str> {
        self.map_family(|&id| store.text_res(id))
    }
}

/// Paragraph-content-local placement of one inline embedded widget box (`WidgetSpan` /
/// `Display::InlineBlock` / `Display::InlineFlex`) computed during inline paragraph layout.
pub type PlaceholderLayout = nativeview_abi::NvPlaceholderLayout;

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

    /// Lays `text` out once, with `ranges` (in order, without overlaps) in their own weight,
    /// slant, or family: caret, pointer hits, selection boxes, and lines are read from the result.
    fn text_layout(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        ranges: &[StyledRange],
        max_width: Option<f32>,
    ) -> TextLayout {
        let _ = ranges;
        TextLayout::from_carets(self, text, style, max_width)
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

    /// Measures `paragraph` and returns `(width, height, first_baseline)`, where `first_baseline`
    /// is the distance from the content-box top to the first line's alphabetic baseline (`None`
    /// when empty).
    #[inline]
    fn measure_paragraph_with_baseline(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
        layout_hash: Option<u64>,
    ) -> (f32, f32, Option<f32>) {
        let (w, h) = self.measure_paragraph_keyed(paragraph, max_width, layout_hash);
        (w, h, default_paragraph_first_baseline(paragraph, h))
    }

    /// Measures a paragraph containing inline embedded widget placeholders
    /// (`NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS`) and writes each placeholder's paragraph-content-local
    /// placement into `out`.
    fn layout_paragraph_placeholders(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
        out: &mut Vec<PlaceholderLayout>,
    ) -> (f32, f32) {
        heuristic_layout_paragraph_placeholders(paragraph, max_width, out)
    }

    /// Clears any internal measurement cache (e.g. when viewport DPR / font metrics change).
    #[inline]
    fn clear_cache(&self) {}

    /// Monotonic font/locale/scale epoch bumped whenever font resolution or glyph metrics change.
    #[inline]
    fn font_epoch(&self) -> u64 {
        0
    }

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
        crate::text_layout::heuristic_measure(text, style, max_width)
    }

    fn text_layout(&self, text: &str, style: &TextStyle<&str>, _ranges: &[StyledRange], max_width: Option<f32>) -> TextLayout {
        crate::text_layout::heuristic_text_layout(text, style, max_width)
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

    fn text_layout(
        &self,
        text: &str,
        style: &TextStyle<&str>,
        ranges: &[StyledRange],
        max_width: Option<f32>,
    ) -> TextLayout {
        (**self).text_layout(text, style, ranges, max_width)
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
    fn measure_paragraph_with_baseline(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
        layout_hash: Option<u64>,
    ) -> (f32, f32, Option<f32>) {
        (**self).measure_paragraph_with_baseline(paragraph, max_width, layout_hash)
    }

    fn layout_paragraph_placeholders(
        &self,
        paragraph: &NvTextParagraphView,
        max_width: Option<f32>,
        out: &mut Vec<PlaceholderLayout>,
    ) -> (f32, f32) {
        (**self).layout_paragraph_placeholders(paragraph, max_width, out)
    }

    #[inline]
    fn clear_cache(&self) {
        (**self).clear_cache();
    }

    #[inline]
    fn font_epoch(&self) -> u64 {
        (**self).font_epoch()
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
mod tests;
