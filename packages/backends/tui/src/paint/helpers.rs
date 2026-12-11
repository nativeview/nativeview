//! Stateless geometry, color-fill, and text-run attribute helpers for [`super::CellReplaySink`].

use nativeview_abi::{ColorRgba, NvTextRun};
use nativeview_compositor::SceneParagraph;
use nativeview_tables::paint::BackgroundFill;
use nativeview_tables::tables::{FontStyle, TextAlign, TextDecoration};

use crate::cell::CellAttrs;

#[inline]
pub(super) fn mul_affine(lhs: [f32; 6], rhs: [f32; 6]) -> [f32; 6] {
    [
        lhs[0] * rhs[0] + lhs[2] * rhs[1],
        lhs[1] * rhs[0] + lhs[3] * rhs[1],
        lhs[0] * rhs[2] + lhs[2] * rhs[3],
        lhs[1] * rhs[2] + lhs[3] * rhs[3],
        lhs[0] * rhs[4] + lhs[2] * rhs[5] + lhs[4],
        lhs[1] * rhs[4] + lhs[3] * rhs[5] + lhs[5],
    ]
}

#[inline]
pub(super) fn first_fill_color(fill: &BackgroundFill) -> Option<ColorRgba> {
    match fill {
        BackgroundFill::Solid(c) => Some(*c),
        BackgroundFill::WideSolid(w) => Some(w.to_srgb_gamut_mapped()),
        BackgroundFill::Linear(g) => g.stops.first().map(|s| s.color),
        BackgroundFill::Radial(g) => g.stops.first().map(|s| s.color),
    }
}

#[inline]
pub(super) fn align_offset(align: TextAlign, box_cols: usize, line_cols: usize) -> usize {
    if box_cols <= line_cols {
        return 0;
    }
    match align {
        TextAlign::Center => (box_cols - line_cols) / 2,
        TextAlign::End | TextAlign::Right => box_cols - line_cols,
        TextAlign::Start | TextAlign::Left | TextAlign::Justify => 0,
    }
}

#[inline]
pub(super) fn text_align_from_u8(raw: u8) -> TextAlign {
    match raw {
        1 => TextAlign::End,
        2 => TextAlign::Left,
        3 => TextAlign::Right,
        4 => TextAlign::Center,
        5 => TextAlign::Justify,
        _ => TextAlign::Start,
    }
}

#[inline]
pub(super) fn find_run_for_byte(
    runs: &[NvTextRun],
    byte: usize,
) -> (Option<usize>, Option<&NvTextRun>) {
    for (idx, run) in runs.iter().enumerate() {
        let start = run.text_off.as_usize();
        let end = start.saturating_add(run.text_len.as_usize());
        if byte >= start && byte < end {
            return (Some(idx), Some(run));
        }
    }
    (None, runs.first())
}

#[inline]
pub(super) fn attrs_from_run(run: &NvTextRun) -> CellAttrs {
    let mut attrs = CellAttrs::NONE;
    if run.font_weight >= 600 {
        attrs = attrs.union(CellAttrs::BOLD);
    }
    if run.font_style == (FontStyle::Italic as u8) || run.font_style == (FontStyle::Oblique as u8)
    {
        attrs = attrs.union(CellAttrs::ITALIC);
    }
    let deco = TextDecoration::from_bits_truncate(run.text_decoration);
    if deco.contains(TextDecoration::UNDERLINE) {
        attrs = attrs.union(CellAttrs::UNDERLINE);
    }
    if deco.contains(TextDecoration::LINE_THROUGH) {
        attrs = attrs.union(CellAttrs::STRIKE);
    }
    attrs
}

#[inline]
pub(super) fn is_run_focused(para: &SceneParagraph, idx: usize) -> bool {
    if idx < 128 {
        (para.focused_run_bits & (1u128 << idx)) != 0
    } else {
        para.focused_run_extra.binary_search(&(idx as u32)).is_ok()
    }
}
