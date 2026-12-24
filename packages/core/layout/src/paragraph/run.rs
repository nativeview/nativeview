//! One [`NvTextRun`] from a resolved [`TextStyle`]: the single mapping every run producer (the
//! paragraph compiler, the host measurement bridge) shares.

use nativeview_abi::{
    ArenaOffset, ByteLen, NvTextRun, TextRunFlags, NV_LINE_HEIGHT_AUTO, NV_LINE_HEIGHT_PERCENT,
    NV_LINE_HEIGHT_POINTS,
};
use nativeview_tables::tables::WhiteSpace;

use crate::measure::TextStyle;

/// Where a run's axes and features sit in `NvTextParagraphView::font_settings`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunFontSettings {
    /// First axis index.
    pub var_off: u16,
    /// Axis count.
    pub var_len: u16,
    /// First feature index.
    pub feat_off: u16,
    /// Feature count.
    pub feat_len: u16,
}

use nativeview_abi::num::finite_or_f32 as finite_or;

/// The run `style` paints, its family at `family_off..family_off + family_len` of the paragraph's
/// family slab and its settings at `fonts`. Text range, node, background and the
/// interactive / hidden flags stay at their defaults for the caller to set.
#[inline]
pub fn style_text_run<F>(
    style: &TextStyle<F>,
    family_off: u32,
    family_len: u32,
    fonts: RunFontSettings,
) -> NvTextRun {
    let font_size = if style.font_size.is_finite() && style.font_size >= 0.0 { style.font_size } else { 16.0 };
    // `NaN` / `inf` / negative heights are invalid CSS and measure as `normal`; this is the one
    // gate every producer passes, so no host ever sees an invalid explicit line height.
    let lh = style.line_height;
    let (line_height, line_height_unit) = match lh.value() {
        v if lh.is_auto() || !v.is_finite() || v < 0.0 => (0.0, NV_LINE_HEIGHT_AUTO),
        v if lh.is_percent() => (v, NV_LINE_HEIGHT_PERCENT),
        v => (v, NV_LINE_HEIGHT_POINTS),
    };
    let run_flags = if matches!(style.white_space, WhiteSpace::NoWrap | WhiteSpace::Pre) {
        TextRunFlags::NOWRAP
    } else {
        TextRunFlags::EMPTY
    };
    NvTextRun {
        color: style.color.0,
        font_size,
        letter_spacing: finite_or(style.letter_spacing, 0.0),
        line_height,
        font_family_off: ArenaOffset(family_off),
        font_family_len: ByteLen(family_len),
        font_weight: style.font_weight.clamp(100, 900),
        line_height_unit,
        font_style: style.font_style as u8,
        text_decoration: style.text_decoration.bits(),
        text_decoration_style: style.text_decoration_style as u8,
        run_flags,
        font_variations: style.font_variations.raw(),
        font_var_off: fonts.var_off,
        font_var_len: fonts.var_len,
        font_features: style.font_features.raw(),
        font_feat_off: fonts.feat_off,
        font_feat_len: fonts.feat_len,
        baseline_shift: finite_or(style.baseline_shift, 0.0),
        ..NvTextRun::default()
    }
}
