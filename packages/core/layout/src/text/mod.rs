//! Where every line and every character of a text stands ([`TextLayout`]): the one answer from
//! which caret, pointer hits, selection boxes, and movement between lines are read.

use core::ops::Range;

use nativeview_engine::editing::{
    clamp_grapheme_boundary, grapheme_boundaries, grapheme_count, grapheme_fraction_in,
    grapheme_prefix,
};

pub mod cjk_break;
pub(crate) mod cjk_tables;
pub(crate) mod inherit;
pub(crate) mod metrics;

use crate::measure::{TextMeasurer, TextStyle};
use self::metrics::{CaretRect, TextHitPosition};

/// A part of a text whose glyphs differ from the rest, so that it takes a different width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StyledRange {
    /// First byte.
    pub start: usize,
    /// End byte.
    pub end: usize,
    /// CSS weight (`0` = the weight of the text).
    pub font_weight: u16,
    /// Slanted glyphs.
    pub italic: bool,
    /// Glyphs of the monospace family.
    pub monospace: bool,
}

/// Characters drawn as one unit: a letter, an emoji, or a ligature.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextCluster {
    /// First byte.
    pub start: usize,
    /// End byte.
    pub end: usize,
    /// Left edge in content-box local points.
    pub x: f32,
    /// Advance in logical points.
    pub width: f32,
    /// Runs from right to left.
    pub rtl: bool,
}

/// One visual line.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    /// First byte.
    pub start: usize,
    /// End of the line without its line break. Where a line wraps, the next one starts here.
    pub end: usize,
    /// Top edge in content-box local points.
    pub y: f32,
    /// Height in logical points.
    pub height: f32,
    /// The line reads from right to left.
    pub rtl: bool,
    /// Its part of [`TextLayout::clusters`].
    pub clusters: Range<usize>,
}

/// A laid-out text. An empty text has one empty line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextLayout {
    /// Visual lines, top to bottom.
    pub lines: Vec<TextLine>,
    /// Clusters of all lines, each line's part in the order of the text.
    pub clusters: Vec<TextCluster>,
    /// Drawn on a grid of character cells: a hit anywhere on a character means the place before
    /// it, not the nearer of its two sides.
    pub cells: bool,
}

impl TextLayout {
    /// The layout of an empty text.
    pub fn empty(line_height: f32) -> Self {
        Self {
            lines: vec![TextLine {
                start: 0,
                end: 0,
                y: 0.0,
                height: line_height,
                rtl: false,
                clusters: 0..0,
            }],
            clusters: Vec::new(),
            cells: false,
        }
    }

    /// The layout of an empty text drawn on a discrete character-cell grid.
    pub fn empty_cells(line_height: f32) -> Self {
        Self {
            cells: true,
            ..Self::empty(line_height)
        }
    }

    /// Asks `measurer` where the caret stands before every character: for measurers that know no
    /// lines themselves. They take no [`StyledRange`]s into account.
    pub fn from_carets<M: TextMeasurer + ?Sized>(
        measurer: &M,
        text: &str,
        style: &TextStyle<&str>,
        max_width: Option<f32>,
    ) -> Self {
        let caret = |at: usize| measurer.caret_rect(text, style, max_width, at);
        if text.is_empty() {
            return Self::empty(caret(0).height);
        }
        let mut out = Self::default();
        let mut open = false;
        let stops = grapheme_boundaries(text);
        for (ix, &start) in stops.iter().enumerate() {
            let end = stops.get(ix + 1).copied().unwrap_or(text.len());
            let rect = caret(start);
            if open && out.lines.last().is_some_and(|line| rect.y > line.y) {
                open = false;
            }
            if !open {
                out.lines.push(TextLine {
                    start,
                    end: start,
                    y: rect.y,
                    height: rect.height,
                    rtl: false,
                    clusters: out.clusters.len()..out.clusters.len(),
                });
                open = true;
            }
            let glyph = &text[start..end];
            if matches!(glyph, "\n" | "\r" | "\r\n") {
                open = false;
            } else if !glyph.is_empty() {
                out.clusters.push(TextCluster {
                    start,
                    end,
                    x: rect.x,
                    width: measurer.measure(glyph, style, None).0,
                    rtl: false,
                });
                if let Some(line) = out.lines.last_mut() {
                    line.end = end;
                    line.clusters.end = out.clusters.len();
                }
            }
        }
        out
    }

    /// The line that `offset` stands on. Where a line wraps, that is the line it starts.
    pub fn line_at(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|line| line.start <= offset)
            .saturating_sub(1)
    }

    /// The caret before the character at `offset`.
    pub fn caret(&self, text: &str, offset: usize) -> CaretRect {
        let offset = clamp_grapheme_boundary(text, offset);
        let Some(line) = self.lines.get(self.line_at(offset)) else {
            return CaretRect::default();
        };
        CaretRect {
            x: self.caret_x(text, line, offset).max(0.0),
            y: line.y,
            width: 1.0,
            height: line.height,
        }
    }

    fn caret_x(&self, text: &str, line: &TextLine, offset: usize) -> f32 {
        let clusters = &self.clusters[line.clusters.clone()];
        let after = |c: &TextCluster| if c.rtl { c.x } else { c.x + c.width };
        let Some(ix) = clusters.iter().position(|c| offset < c.end) else {
            return clusters.last().map_or(0.0, after);
        };
        let cluster = &clusters[ix];
        // Where the writing direction turns away from that of the line, the caret stays with the
        // line's own direction.
        if offset <= cluster.start
            && cluster.rtl != line.rtl
            && let Some(before) = ix.checked_sub(1).map(|ix| &clusters[ix])
            && before.rtl == line.rtl
        {
            return after(before);
        }
        let share = if offset <= cluster.start {
            0.0
        } else if offset >= cluster.end {
            1.0
        } else {
            let (passed, parts) = grapheme_fraction_in(
                &text[cluster.start..cluster.end],
                offset.saturating_sub(cluster.start),
            );
            passed as f32 / parts as f32
        };
        cluster.x + cluster.width * if cluster.rtl { 1.0 - share } else { share }
    }

    /// The place in the text nearest to a point.
    pub fn hit(&self, text: &str, x: f32, y: f32) -> TextHitPosition {
        if !x.is_finite() || !y.is_finite() {
            return TextHitPosition::default();
        }
        let line = self
            .lines
            .partition_point(|line| line.y + line.height <= y)
            .min(self.lines.len().saturating_sub(1));
        self.hit_line(text, line, x)
    }

    /// The place on line `line` nearest to `x`: what an arrow key up or down aims at.
    pub fn hit_line(&self, text: &str, line: usize, x: f32) -> TextHitPosition {
        let Some(line) = self.lines.get(line) else {
            return TextHitPosition::default();
        };
        let clusters = &self.clusters[line.clusters.clone()];
        let distance = |c: &TextCluster| (c.x - x).max(x - (c.x + c.width)).max(0.0);
        let Some(hit) = clusters
            .iter()
            .filter(|c| c.width > 0.0)
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            .or(clusters.first())
        else {
            return TextHitPosition {
                byte_offset: line.start,
                trailing: false,
            };
        };
        let slice = &text[hit.start..hit.end];
        let parts = grapheme_count(slice).max(1);
        let share = if hit.width > 0.0 {
            ((x - hit.x) / hit.width).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let read = if hit.rtl { 1.0 - share } else { share } * parts as f32;
        let part = (read as usize).min(parts - 1);
        // The middle belongs to the right half.
        let half = read - part as f32;
        let trailing = if self.cells {
            x >= hit.x + hit.width
        } else if hit.rtl {
            half > 0.5
        } else {
            half >= 0.5
        };
        let target_idx = part + usize::from(trailing);
        let at = if target_idx >= parts {
            slice.len()
        } else {
            grapheme_prefix(slice, target_idx).len()
        };
        TextHitPosition {
            byte_offset: clamp_grapheme_boundary(text, hit.start + at),
            trailing,
        }
    }

    /// The boxes that a selection of `range` covers, top to bottom. Mixed writing directions give
    /// several boxes on one line. A selected empty line gets a narrow box, so that one can see it.
    pub fn boxes(&self, text: &str, range: Range<usize>) -> Vec<CaretRect> {
        let mut out = Vec::new();
        self.boxes_into(text, range, &mut out);
        out
    }

    /// Appends the visual selection boxes of `range` into `out` after clearing it, reusing `out`'s
    /// capacity for zero steady-state heap allocations on scroll and repaint frames.
    pub fn boxes_into(&self, text: &str, range: Range<usize>, out: &mut Vec<CaretRect>) {
        out.clear();
        if range.start >= range.end {
            return;
        }
        for line in &self.lines {
            if line.start >= range.end {
                break;
            }
            if line.start == line.end {
                if range.start <= line.start {
                    out.push(CaretRect {
                        x: 0.0,
                        y: line.y,
                        width: (line.height * 0.25).max(1.0),
                        height: line.height,
                    });
                }
                continue;
            }
            let line_base = out.len();
            for c in &self.clusters[line.clusters.clone()] {
                let (start, end) = (range.start.max(c.start), range.end.min(c.end));
                if start >= end {
                    continue;
                }
                let (left, right) = if start <= c.start && end >= c.end {
                    (c.x, c.x + c.width)
                } else {
                    let cluster_x = |at: usize| {
                        if at <= c.start {
                            if c.rtl { c.x + c.width } else { c.x }
                        } else if at >= c.end {
                            if c.rtl { c.x } else { c.x + c.width }
                        } else {
                            let (passed, parts) = grapheme_fraction_in(
                                &text[c.start..c.end],
                                at.saturating_sub(c.start),
                            );
                            let share = passed as f32 / parts as f32;
                            c.x + c.width * if c.rtl { 1.0 - share } else { share }
                        }
                    };
                    let (a, b) = (cluster_x(start), cluster_x(end));
                    (a.min(b), a.max(b))
                };
                // Stream-merge contiguous same-line cluster rects in place so long single-line
                // selections never push 1 rect per cluster before merging.
                if let Some(prev) = out[line_base..].last_mut() {
                    let prev_right = prev.x + prev.width;
                    if left <= prev_right + 0.5 && right + 0.5 >= prev.x {
                        let nl = prev.x.min(left);
                        let nr = prev_right.max(right);
                        prev.x = nl;
                        prev.width = nr - nl;
                        continue;
                    }
                }
                out.push(CaretRect {
                    x: left,
                    y: line.y,
                    width: right - left,
                    height: line.height,
                });
            }
            if out.len() - line_base > 1 {
                out[line_base..].sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
                let mut write = line_base;
                for read in line_base..out.len() {
                    let r = out[read];
                    if write > line_base {
                        let prev = &mut out[write - 1];
                        if r.x - (prev.x + prev.width) < 0.5 {
                            let right = (prev.x + prev.width).max(r.x + r.width);
                            prev.width = right - prev.x;
                            continue;
                        }
                    }
                    out[write] = r;
                    write += 1;
                }
                out.truncate(write);
            }
        }
    }
}

/// Zero-allocation streaming scalar count matching [`nativeview_tables::tables::TextTransform`]
/// across grapheme clusters while preserving word-start state for `Capitalize`.
#[inline]
fn transformed_cluster_scalars(
    glyph: &str,
    transform: nativeview_tables::tables::TextTransform,
    at_word_start: &mut bool,
) -> usize {
    use nativeview_tables::tables::TextTransform;
    match transform {
        TextTransform::None => glyph.chars().count().max(1),
        TextTransform::Uppercase => glyph.chars().map(|ch| ch.to_uppercase().count()).sum::<usize>().max(1),
        TextTransform::Lowercase => glyph.chars().map(|ch| ch.to_lowercase().count()).sum::<usize>().max(1),
        TextTransform::Capitalize => {
            let mut n = 0usize;
            for ch in glyph.chars() {
                if ch.is_alphanumeric() {
                    if *at_word_start {
                        n += ch.to_uppercase().count();
                        *at_word_start = false;
                    } else {
                        n += 1;
                    }
                } else {
                    n += 1;
                    if ch != '\'' && ch != '\u{2019}' {
                        *at_word_start = true;
                    }
                }
            }
            n.max(1)
        }
    }
}

/// Shared single-pass whole-cluster line breaker used by BOTH [`HeuristicTextMeasurer::measure`]
/// and [`HeuristicTextMeasurer::text_layout`] so measured height and laid-out lines always match.
fn walk_heuristic_lines(
    text: &str,
    style: &TextStyle<&str>,
    max_width: Option<f32>,
    mut out: Option<&mut TextLayout>,
) -> (f32, u32, f32, bool) {
    use crate::measure::HeuristicTextMeasurer;
    let fs = if style.font_size.is_finite() && style.font_size > 0.0 {
        style.font_size
    } else {
        HeuristicTextMeasurer::DEFAULT_FONT_SIZE
    };
    let sized = TextStyle { font_size: fs, ..*style };
    let char_w = (fs * HeuristicTextMeasurer::CHAR_WIDTH_FACTOR + style.letter_spacing).max(0.0);
    let line_h = sized
        .line_height_points()
        .unwrap_or(fs * HeuristicTextMeasurer::LINE_HEIGHT_FACTOR);
    if text.is_empty() || style.font_size == 0.0 {
        return (0.0, 0, line_h, false);
    }
    let wrap_mw = max_width
        .filter(|mw| style.wraps() && mw.is_finite() && *mw > 0.0)
        .map(|mw| (mw, (mw * 1e-5).max(1e-5)));
    if let Some((mw, _)) = wrap_mw
        && char_w > 0.0
        && cjk_break::contains_cjk(text)
    {
        return cjk_break::walk_heuristic_lines_cjk(text, style, mw, char_w, line_h, out);
    }
    let max_line_idx = (style.max_lines > 0).then(|| style.max_lines - 1);
    let (mut line_idx, mut line_count, mut col_x, mut max_line_w) = (0u32, 0u32, 0.0f32, 0.0f32);
    let (mut open, mut ended_with_break, mut soft_wrapped, mut at_word_start) =
        (false, false, false, true);
    let push_line = |out: &mut Option<&mut TextLayout>, idx: u32, pos: usize| {
        if let Some(tl) = out.as_deref_mut() {
            tl.lines.push(TextLine {
                start: pos,
                end: pos,
                y: idx as f32 * line_h,
                height: line_h,
                rtl: false,
                clusters: tl.clusters.len()..tl.clusters.len(),
            });
        }
    };
    for (pos, glyph) in nativeview_engine::editing::grapheme_indices(text) {
        let next = pos + glyph.len();
        if matches!(glyph, "\n" | "\r" | "\r\n") {
            at_word_start = true;
            if !open {
                push_line(&mut out, line_idx, pos);
                line_count = line_count.saturating_add(1);
            } else {
                max_line_w = max_line_w.max(col_x);
            }
            if max_line_idx.is_some_and(|lim| line_idx >= lim) {
                ended_with_break = false;
                break;
            }
            line_idx = line_idx.saturating_add(1);
            col_x = 0.0;
            open = false;
            ended_with_break = true;
            continue;
        }
        ended_with_break = false;
        let char_count = transformed_cluster_scalars(glyph, style.text_transform, &mut at_word_start);
        let gw = char_w * char_count as f32;
        if let Some((mw, eps)) = wrap_mw
            && char_w > 0.0
            && col_x > 0.0
            && col_x + gw > mw + eps
        {
            soft_wrapped = true;
            max_line_w = max_line_w.max(col_x);
            if max_line_idx.is_some_and(|lim| line_idx >= lim) {
                break;
            }
            line_idx = line_idx.saturating_add(1);
            col_x = 0.0;
            open = false;
        }
        if !open {
            push_line(&mut out, line_idx, pos);
            line_count = line_count.saturating_add(1);
            open = true;
        }
        if let Some(tl) = out.as_deref_mut() {
            tl.clusters.push(TextCluster { start: pos, end: next, x: col_x, width: gw, rtl: false });
            if let Some(l) = tl.lines.last_mut() {
                l.end = next;
                l.clusters.end = tl.clusters.len();
            }
        }
        col_x += gw;
    }
    if open {
        max_line_w = max_line_w.max(col_x);
    }
    if ended_with_break && max_line_idx.is_none_or(|lim| line_idx <= lim) {
        push_line(&mut out, line_idx, text.len());
        line_count = line_count.saturating_add(1);
    }
    (max_line_w, line_count, line_h, soft_wrapped)
}

/// O(N) single-pass width/height measurement sharing [`walk_heuristic_lines`] with [`heuristic_text_layout`].
pub(crate) fn heuristic_measure(
    text: &str,
    style: &TextStyle<&str>,
    max_width: Option<f32>,
) -> (f32, f32) {
    if text.is_empty() || style.font_size == 0.0 {
        return (0.0, 0.0);
    }
    match max_width.filter(|_| style.wraps()) {
        Some(mw) if !mw.is_finite() || mw <= 0.0 => {
            // Min-content probe (e.g. Yoga `AtMost 0` or Taffy `MinContent`).
            let (_, lines, line_h, _) = walk_heuristic_lines(text, style, None, None);
            (0.0, lines.max(1) as f32 * line_h)
        }
        Some(mw) => {
            let (max_line_w, lines, line_h, soft_wrapped) =
                walk_heuristic_lines(text, style, Some(mw), None);
            let w = if soft_wrapped { mw } else { max_line_w.max(1.0).min(mw) };
            (w, lines.max(1) as f32 * line_h)
        }
        None => {
            let (max_line_w, lines, line_h, _) = walk_heuristic_lines(text, style, None, None);
            (max_line_w.max(1.0), lines.max(1) as f32 * line_h)
        }
    }
}

/// O(N) single-pass [`TextLayout`] builder matching [`crate::measure::HeuristicTextMeasurer`].
pub(crate) fn heuristic_text_layout(
    text: &str,
    style: &TextStyle<&str>,
    max_width: Option<f32>,
) -> TextLayout {
    let mut out = TextLayout {
        lines: Vec::with_capacity(4),
        clusters: Vec::with_capacity(text.len().min(64)),
        cells: false,
    };
    let (_, _, line_h, _) = walk_heuristic_lines(text, style, max_width, Some(&mut out));
    if out.lines.is_empty() {
        TextLayout::empty(line_h)
    } else {
        out
    }
}

#[cfg(test)]
mod heuristic_layout_tests {
    use super::*;
    use crate::measure::{HeuristicTextMeasurer, TextMeasurer};

    #[test]
    fn heuristic_text_layout_trailing_breaks_crlf_and_caret_end() {
        let style = TextStyle::<&str> { font_size: 16.0, ..Default::default() };
        let tl = HeuristicTextMeasurer.text_layout("a\n", &style, &[], None);
        assert_eq!(tl.lines.len(), 2);
        assert_eq!(tl.lines[1].start, 2);
        let end_caret = tl.caret("a\n", 2);
        assert!(end_caret.y > tl.lines[0].y, "end-of-doc caret after trailing LF sits on line 1");

        let crlf = HeuristicTextMeasurer.text_layout("a\r\n", &style, &[], None);
        assert_eq!(crlf.lines.len(), 2);
        assert_eq!(crlf.lines[1].start, 3);

        let blanks = HeuristicTextMeasurer.text_layout("\n\n", &style, &[], None);
        assert_eq!(blanks.lines.len(), 3);

        let capped = TextStyle::<&str> { font_size: 16.0, max_lines: 2, ..Default::default() };
        assert_eq!(HeuristicTextMeasurer.text_layout("\n\n", &capped, &[], None).lines.len(), 2);
    }

    #[test]
    fn heuristic_measure_and_text_layout_agree_on_narrow_whole_cluster_wrap() {
        // 5 ASCII chars at 16pt (9.28pt advance) inside 25pt -> 2 + 2 + 1 = 3 lines (not ceil(46.4/25) = 2).
        let style = TextStyle::<&str> { font_size: 16.0, ..Default::default() };
        let expected_h = 3.0 * 16.0 * HeuristicTextMeasurer::LINE_HEIGHT_FACTOR;
        let (_, mh) = HeuristicTextMeasurer.measure("abcde", &style, Some(25.0));
        let tl = HeuristicTextMeasurer.text_layout("abcde", &style, &[], Some(25.0));
        assert_eq!(tl.lines.len(), 3);
        let lh = tl.lines.last().map_or(0.0, |l| l.y + l.height);
        assert!((mh - expected_h).abs() < 1e-4, "measure height {mh} != expected {expected_h}");
        assert!((lh - expected_h).abs() < 1e-4, "layout height {lh} != expected {expected_h}");
        assert!((mh - lh).abs() < 1e-4, "measure ({mh}) and text_layout ({lh}) heights must match");
    }

    #[test]
    fn heuristic_capitalize_preserves_word_state_across_clusters_without_expanding_medial_eszett() {
        // "aß" under Capitalize -> "Aß" = 2 scalar advances (not 3 from resetting word start per cluster).
        let style = TextStyle::<&str> {
            font_size: 20.0,
            text_transform: nativeview_tables::tables::TextTransform::Capitalize,
            ..Default::default()
        };
        let char_w = 20.0 * HeuristicTextMeasurer::CHAR_WIDTH_FACTOR;
        let line_h = 20.0 * HeuristicTextMeasurer::LINE_HEIGHT_FACTOR;
        let two_w = 2.0 * char_w;
        // Width fits 2 advances (`23.2pt`) cleanly but would wrap a 3-advance expansion (`34.8pt`).
        let (mw, mh) = HeuristicTextMeasurer.measure("aß", &style, Some(two_w + 1.0));
        let tl = HeuristicTextMeasurer.text_layout("aß", &style, &[], Some(two_w + 1.0));
        assert!((mw - two_w).abs() < 1e-4, "expected 2 advances ({two_w}), got {mw}");
        assert!((mh - line_h).abs() < 1e-4, "expected 1 line ({line_h}), got {mh}");
        assert_eq!(tl.lines.len(), 1);
        assert_eq!(tl.clusters.len(), 2);
        assert!((tl.clusters[1].width - char_w).abs() < 1e-4, "medial ß must stay 1 advance");
        // Word-initial ß ("ßa" -> "SSa") expands to 2 + 1 = 3 advances.
        let (iw, _) = HeuristicTextMeasurer.measure("ßa", &style, None);
        assert!((iw - 3.0 * char_w).abs() < 1e-4, "initial ß must expand to 3 advances, got {iw}");
    }
}
