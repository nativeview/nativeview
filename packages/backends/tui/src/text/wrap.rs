//! Single shared zero-allocation cell line breaker used by both [`super::CellTextMeasurer`] and
//! [`crate::paint::CellReplaySink`] so layout measurement and painted cells never diverge.

use nativeview_abi::NvTextParagraphView;
use nativeview_layout::TextStyle;
use nativeview_tables::tables::{OverflowWrap, TextAlign, WhiteSpace, WordBreak};
use unicode_segmentation::UnicodeSegmentation;

use super::width::grapheme_width;

/// Computes the horizontal column shift for a line of width `line_cols` inside a `box_cols`-wide
/// box under `align`. Shared between [`super::CellTextMeasurer`] and [`crate::paint::CellReplaySink`].
#[inline]
pub fn align_offset(align: TextAlign, box_cols: usize, line_cols: usize) -> usize {
    if box_cols <= line_cols {
        return 0;
    }
    match align {
        TextAlign::Center => (box_cols - line_cols) / 2,
        TextAlign::End | TextAlign::Right => box_cols - line_cols,
        TextAlign::Start | TextAlign::Left | TextAlign::Justify => 0,
    }
}

/// One visual line emitted by [`for_each_cell_line`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellLine<'a> {
    /// Borrowed UTF-8 slice of the original text for this visual line (excluding trailing `\n`).
    pub text: &'a str,
    /// Start byte offset into the original text.
    pub byte_start: usize,
    /// Exclusive end byte offset into the original text.
    pub byte_end: usize,
    /// Display width of this line in terminal columns.
    pub cols: usize,
}

/// Line-breaking policy derived from [`TextStyle`] or [`NvTextParagraphView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrapOptions {
    /// Maximum line width in terminal columns (`None` = unconstrained).
    pub max_cols: Option<usize>,
    /// Maximum number of visual lines (`0` = unlimited).
    pub max_lines: u32,
    /// Whether soft wrapping is allowed.
    pub wrap: bool,
    /// Break between any two graphemes (`word-break: break-all`).
    pub break_all: bool,
    /// Allow breaking an overflowing unbreakable word (`overflow-wrap: break-word`/`anywhere` or
    /// `word-break: break-word`).
    pub break_word: bool,
    /// DEC mode 2027 grapheme-width flag.
    pub mode_2027: bool,
}

impl WrapOptions {
    /// Builds [`WrapOptions`] from a single-run [`TextStyle`].
    #[inline]
    pub fn from_style(style: &TextStyle<&str>, max_cols: Option<usize>, mode_2027: bool) -> Self {
        let wrap = !matches!(style.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre);
        let break_all = matches!(style.word_break, WordBreak::BreakAll);
        let break_word = matches!(style.word_break, WordBreak::BreakWord)
            || matches!(
                style.overflow_wrap,
                OverflowWrap::BreakWord | OverflowWrap::Anywhere
            );
        Self {
            max_cols,
            max_lines: style.max_lines,
            wrap,
            break_all,
            break_word,
            mode_2027,
        }
    }

    /// Builds [`WrapOptions`] from a compiled [`NvTextParagraphView`].
    #[inline]
    pub fn from_paragraph(
        view: &NvTextParagraphView,
        max_cols: Option<usize>,
        mode_2027: bool,
    ) -> Self {
        let ws = WhiteSpace::from_word(u32::from(view.white_space));
        let wb = WordBreak::from_word(u32::from(view.word_break));
        let ow = OverflowWrap::from_word(u32::from(view.overflow_wrap));
        let wrap = !matches!(ws, WhiteSpace::NoWrap | WhiteSpace::Pre);
        let break_all = matches!(wb, WordBreak::BreakAll);
        let break_word = matches!(wb, WordBreak::BreakWord)
            || matches!(ow, OverflowWrap::BreakWord | OverflowWrap::Anywhere);
        Self {
            max_cols,
            max_lines: view.max_lines,
            wrap,
            break_all,
            break_word,
            mode_2027,
        }
    }
}

/// Streams visual lines of `text` into `emit` with zero heap allocations.
///
/// Both [`super::CellTextMeasurer`] and [`crate::paint::CellReplaySink`] call this function so
/// measured dimensions, caret positions, hit testing, and painted glyphs are guaranteed to agree.
pub fn for_each_cell_line<'a>(
    text: &'a str,
    opts: WrapOptions,
    mut emit: impl FnMut(CellLine<'a>),
) {
    if text.is_empty() {
        return;
    }

    let max_lines = if opts.max_lines == 0 {
        u32::MAX
    } else {
        opts.max_lines
    };
    let mut emitted: u32 = 0;

    let mut pos = 0usize;
    let bytes = text.as_bytes();
    let total = bytes.len();

    while pos <= total && emitted < max_lines {
        // Locate next hard newline.
        let mut hard_end = pos;
        while hard_end < total && bytes[hard_end] != b'\n' {
            hard_end += 1;
        }
        let line_end = if hard_end > pos && bytes[hard_end - 1] == b'\r' {
            hard_end - 1
        } else {
            hard_end
        };
        let next_pos = if hard_end < total {
            hard_end + 1
        } else {
            total + 1
        };

        let seg = &text[pos..line_end];
        if seg.is_empty() {
            emit(CellLine {
                text: "",
                byte_start: pos,
                byte_end: pos,
                cols: 0,
            });
            emitted += 1;
            pos = next_pos;
            continue;
        }

        let limit = if opts.wrap {
            opts.max_cols.map(|c| c.max(1))
        } else {
            None
        };

        match limit {
            None => {
                let cols = seg
                    .graphemes(true)
                    .map(|g| usize::from(grapheme_width(g, opts.mode_2027)))
                    .sum();
                emit(CellLine {
                    text: seg,
                    byte_start: pos,
                    byte_end: line_end,
                    cols,
                });
                emitted += 1;
            }
            Some(max_cols) => {
                wrap_hard_segment(seg, pos, max_cols, opts, max_lines, &mut emitted, &mut emit);
            }
        }

        pos = next_pos;
    }
}

fn wrap_hard_segment<'a>(
    seg: &'a str,
    base_offset: usize,
    max_cols: usize,
    opts: WrapOptions,
    max_lines: u32,
    emitted: &mut u32,
    emit: &mut impl FnMut(CellLine<'a>),
) {
    let mut line_start = 0usize;
    let mut line_cols = 0usize;
    // Last whitespace break opportunity: `(byte_end_before_ws, cols_before_ws, byte_start_after_ws)`.
    let mut last_break: Option<(usize, usize, usize)> = None;

    let mut iter = seg.grapheme_indices(true).peekable();
    while let Some((g_idx, g)) = iter.next() {
        if *emitted >= max_lines {
            return;
        }
        let g_end = g_idx + g.len();
        let w = usize::from(grapheme_width(g, opts.mode_2027));
        let is_ws = g.chars().all(char::is_whitespace);

        if line_cols + w <= max_cols || line_cols == 0 {
            if is_ws && !opts.break_all {
                // Trim trailing whitespace at the break point when wrapping.
                let prev_end = last_break
                    .filter(|&(_, _, after)| after == g_idx)
                    .map_or(g_idx, |(end_before, _, _)| end_before);
                let prev_cols = last_break
                    .filter(|&(_, _, after)| after == g_idx)
                    .map_or(line_cols, |(_, cols_before, _)| cols_before);
                last_break = Some((prev_end, prev_cols, g_end));
            }
            line_cols += w;
            continue;
        }

        // Adding `g` overflows `max_cols`.
        if is_ws {
            // Trailing space caused overflow: emit line without the space, skip consecutive spaces.
            emit(CellLine {
                text: &seg[line_start..g_idx],
                byte_start: base_offset + line_start,
                byte_end: base_offset + g_idx,
                cols: line_cols,
            });
            *emitted += 1;
            let mut next_start = g_end;
            while let Some(&(ni, ng)) = iter.peek() {
                if ng.chars().all(char::is_whitespace) {
                    next_start = ni + ng.len();
                    iter.next();
                } else {
                    break;
                }
            }
            line_start = next_start;
            line_cols = 0;
            last_break = None;
            continue;
        }

        if let Some((break_end, break_cols, after_ws)) = last_break
            && !opts.break_all
            && break_end > line_start
        {
            emit(CellLine {
                text: &seg[line_start..break_end],
                byte_start: base_offset + line_start,
                byte_end: base_offset + break_end,
                cols: break_cols,
            });
            *emitted += 1;
            if *emitted >= max_lines {
                return;
            }
            // Start new line from `after_ws` through current grapheme `g`.
            line_start = after_ws;
            line_cols = seg[after_ws..g_end]
                .graphemes(true)
                .map(|sg| usize::from(grapheme_width(sg, opts.mode_2027)))
                .sum();
            last_break = None;
            continue;
        }

        // Unbreakable word: only break mid-word when `break_all` or `break_word` is enabled.
        if opts.break_all || opts.break_word {
            emit(CellLine {
                text: &seg[line_start..g_idx],
                byte_start: base_offset + line_start,
                byte_end: base_offset + g_idx,
                cols: line_cols,
            });
            *emitted += 1;
            if *emitted >= max_lines {
                return;
            }
            line_start = g_idx;
            line_cols = w;
            last_break = None;
        } else {
            // `break_word == false`: keep the unbreakable word intact on the current line.
            line_cols += w;
        }
    }

    if *emitted < max_lines && line_start < seg.len() {
        emit(CellLine {
            text: &seg[line_start..],
            byte_start: base_offset + line_start,
            byte_end: base_offset + seg.len(),
            cols: line_cols,
        });
        *emitted += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect_lines(text: &str, max_cols: Option<usize>) -> Vec<(&str, usize)> {
        let mut out = Vec::new();
        for_each_cell_line(
            text,
            WrapOptions {
                max_cols,
                max_lines: 0,
                wrap: true,
                break_all: false,
                break_word: true,
                mode_2027: true,
            },
            |l| out.push((l.text, l.cols)),
        );
        out
    }

    #[test]
    fn wraps_words_hard_breaks_and_wide_cjk() {
        assert_eq!(
            collect_lines("hello world foo", Some(11)),
            vec![("hello world", 11), ("foo", 3)]
        );
        assert_eq!(
            collect_lines("a\nb\n\nc", Some(10)),
            vec![("a", 1), ("b", 1), ("", 0), ("c", 1)]
        );
        // 3 CJK chars = 6 cols; max_cols = 5 fits 2 chars (4 cols) + 1 char (2 cols).
        assert_eq!(
            collect_lines("世界界", Some(5)),
            vec![("世界", 4), ("界", 2)]
        );
    }

    #[test]
    fn respects_max_lines_and_nowrap() {
        let mut out = Vec::new();
        for_each_cell_line(
            "one two three four",
            WrapOptions {
                max_cols: Some(5),
                max_lines: 2,
                wrap: true,
                break_all: false,
                break_word: false,
                mode_2027: true,
            },
            |l| out.push(l.text),
        );
        assert_eq!(out, vec!["one", "two"]);

        let mut nowrap = Vec::new();
        for_each_cell_line(
            "one two three",
            WrapOptions {
                max_cols: Some(5),
                max_lines: 0,
                wrap: false,
                break_all: false,
                break_word: false,
                mode_2027: true,
            },
            |l| nowrap.push(l.text),
        );
        assert_eq!(nowrap, vec!["one two three"]);

        let mut keep_word = Vec::new();
        for_each_cell_line(
            "superlongword next",
            WrapOptions {
                max_cols: Some(6),
                max_lines: 0,
                wrap: true,
                break_all: false,
                break_word: false,
                mode_2027: true,
            },
            |l| keep_word.push(l.text),
        );
        assert_eq!(keep_word, vec!["superlongword", "next"]);
    }
}
