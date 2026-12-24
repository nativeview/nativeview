//! Where every line and every character of a text stands ([`TextLayout`]): the one answer from
//! which caret, pointer hits, selection boxes, and movement between lines are read.

pub(crate) mod inherit;
pub(crate) mod metrics;

use core::ops::Range;

use nativeview_engine::editing::{clamp_grapheme_boundary, grapheme_boundaries};

use crate::measure::{TextMeasurer, TextStyle};
use crate::text::metrics::{CaretRect, TextHitPosition};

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
        let stops = grapheme_boundaries(&text[cluster.start..cluster.end]);
        let parts = stops.len().saturating_sub(1).max(1);
        let passed = stops
            .iter()
            .filter(|&&at| cluster.start + at < offset)
            .count();
        let share = passed as f32 / parts as f32;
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
        let stops = grapheme_boundaries(&text[hit.start..hit.end]);
        let parts = stops.len().saturating_sub(1).max(1);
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
        let at = stops
            .get(part + usize::from(trailing))
            .copied()
            .unwrap_or(hit.end - hit.start);
        TextHitPosition {
            byte_offset: clamp_grapheme_boundary(text, hit.start + at),
            trailing,
        }
    }

    /// The boxes that a selection of `range` covers, top to bottom. Mixed writing directions give
    /// several boxes on one line. A selected empty line gets a narrow box, so that one can see it.
    pub fn boxes(&self, text: &str, range: Range<usize>) -> Vec<CaretRect> {
        let mut out = Vec::new();
        for line in &self.lines {
            if range.start >= range.end || line.start >= range.end {
                break;
            }
            let of_line = |(x, width): (f32, f32)| CaretRect {
                x,
                y: line.y,
                width,
                height: line.height,
            };
            if line.start == line.end {
                if range.start <= line.start {
                    out.push(of_line((0.0, (line.height * 0.25).max(1.0))));
                }
                continue;
            }
            let mut spans: Vec<(f32, f32)> = Vec::new();
            for c in &self.clusters[line.clusters.clone()] {
                let (start, end) = (range.start.max(c.start), range.end.min(c.end));
                if start >= end {
                    continue;
                }
                let one = TextLine {
                    rtl: c.rtl,
                    ..line.clone()
                };
                let edge = |at: usize| match at {
                    at if at >= c.end => {
                        if c.rtl {
                            c.x
                        } else {
                            c.x + c.width
                        }
                    }
                    at => self.caret_x(text, &one, at),
                };
                let (a, b) = (edge(start), edge(end));
                spans.push((a.min(b), a.max(b)));
            }
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut joined: Option<(f32, f32)> = None;
            for (from, to) in spans {
                match &mut joined {
                    Some(last) if from - last.1 < 0.5 => last.1 = last.1.max(to),
                    _ => {
                        out.extend(joined.map(|(a, b)| of_line((a, b - a))));
                        joined = Some((from, to));
                    }
                }
            }
            out.extend(joined.map(|(a, b)| of_line((a, b - a))));
        }
        out
    }
}
