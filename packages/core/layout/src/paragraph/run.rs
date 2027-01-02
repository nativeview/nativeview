//! One [`NvTextRun`] from a resolved [`TextStyle`]: the single mapping every run producer (the
//! paragraph compiler, the host measurement bridge) shares.

use nativeview_abi::{
    ArenaOffset, ByteLen, NodeId, NvFontSetting, NvTextRun, TextRunFlags, Xxh64Hasher,
    NV_LINE_HEIGHT_AUTO, NV_LINE_HEIGHT_PERCENT, NV_LINE_HEIGHT_POINTS, NV_TEXT_DECORATION_SET_COLOR,
    NV_TEXT_DECORATION_SET_OFFSET, NV_TEXT_DECORATION_SET_THICKNESS,
};
use nativeview_engine::InteractionTracker;
use nativeview_store::{NodeStore, ResourceId, Rgba};
use nativeview_tables::font_settings::{Axes, Features, FontSettingKind, FontSettings};
use nativeview_tables::interaction::{CursorKind, style_rules_of};
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{
    Accessibility, AriaRole, Interaction, PointerCaptureMode, TextDecoration, WhiteSpace,
};

use crate::measure::{ResolvedTextStyle, TextStyle};
use crate::responsive::text::apply_patch_to_resolved_text_style;

/// Zero-based index into a paragraph's `font_settings` slab ([`RunFontSettings`]).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontSettingOffset(pub u16);

impl FontSettingOffset {
    /// Zero offset (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u16` offset.
    #[inline(always)]
    pub const fn raw(self) -> u16 {
        self.0
    }
}

impl From<u16> for FontSettingOffset {
    #[inline(always)]
    fn from(v: u16) -> Self {
        Self(v)
    }
}

/// Number of entries in a run's `font_settings` slice ([`RunFontSettings`]).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FontSettingLen(pub u16);

impl FontSettingLen {
    /// Zero length (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u16` entry count.
    #[inline(always)]
    pub const fn raw(self) -> u16 {
        self.0
    }
}

impl From<u16> for FontSettingLen {
    #[inline(always)]
    fn from(v: u16) -> Self {
        Self(v)
    }
}

/// Where a run's axes and features sit in `NvTextParagraphView::font_settings`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RunFontSettings {
    /// First axis index.
    pub var_off: FontSettingOffset,
    /// Axis count.
    pub var_len: FontSettingLen,
    /// First feature index.
    pub feat_off: FontSettingOffset,
    /// Feature count.
    pub feat_len: FontSettingLen,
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
    let line_color = style.text_decoration_color;
    let thickness = TextDecoration::thickness_points(style.text_decoration_thickness, font_size);
    let offset = TextDecoration::underline_offset_points(style.text_underline_offset, font_size);
    let set = |has: bool, flag: u8| if has { flag } else { 0 };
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
        text_decoration_set: set(line_color.is_some(), NV_TEXT_DECORATION_SET_COLOR)
            | set(thickness.is_some(), NV_TEXT_DECORATION_SET_THICKNESS)
            | set(offset.is_some(), NV_TEXT_DECORATION_SET_OFFSET),
        text_decoration_color: line_color.map_or(0, |c| c.0),
        text_decoration_thickness: thickness.unwrap_or(0.0),
        text_underline_offset: offset.unwrap_or(0.0),
        run_flags,
        font_variations: style.font_variations.raw(),
        font_var_off: fonts.var_off.raw(),
        font_var_len: fonts.var_len.raw(),
        font_features: style.font_features.raw(),
        font_feat_off: fonts.feat_off.raw(),
        font_feat_len: fonts.feat_len.raw(),
        baseline_shift: finite_or(style.baseline_shift, 0.0),
        ..NvTextRun::default()
    }
}

#[inline]
pub(super) fn is_inline_node_interactive(store: &NodeStore, id: NodeId) -> bool {
    store.try_row::<Interaction>(id).is_some_and(|i| {
        !i.listeners().is_empty() || i.cursor() != CursorKind::Auto || i.disabled()
            || i.focusable() || i.capture_mode() != PointerCaptureMode::None
            || i.tab_index().is_some()
    }) || style_rules_of(store, id).is_some_and(|r| r.summary_mask().has_any_state_dep())
        || store.try_row::<Accessibility>(id).is_some_and(|a| a.role() == Some(AriaRole::Link))
}

pub(super) fn apply_root_interaction_state_rules(
    store: &NodeStore, id: NodeId, interaction: Option<&InteractionTracker>, style: &mut ResolvedTextStyle,
) {
    crate::responsive::visit_node_style_rules(
        store, id, None, crate::responsive::scope::ContainerScope::default(), None, interaction,
        RuleSummaryMask::AFFECTS_TYPOGRAPHY,
        |_, patch| apply_patch_to_resolved_text_style(store, id, patch, style),
    );
}

#[inline]
pub(super) fn push_run_font_settings(
    store: &NodeStore, style: &ResolvedTextStyle, scratch: &mut Vec<NvFontSetting>, hasher: &mut Xxh64Hasher,
) -> RunFontSettings {
    let (var_off, var_len) = push_settings::<Axes>(store, style.font_variations, scratch, hasher);
    let (feat_off, feat_len) = push_settings::<Features>(store, style.font_features, scratch, hasher);
    RunFontSettings {
        var_off: FontSettingOffset(var_off),
        var_len: FontSettingLen(var_len),
        feat_off: FontSettingOffset(feat_off),
        feat_len: FontSettingLen(feat_len),
    }
}

#[inline]
fn push_settings<K: FontSettingKind>(
    store: &NodeStore, id: ResourceId, scratch: &mut Vec<NvFontSetting>, hasher: &mut Xxh64Hasher,
) -> (u16, u16) {
    hasher.update(&id.raw().to_le_bytes());
    let Some(view) = (!id.is_none()).then(|| store.resource::<FontSettings<K>>(id)).flatten() else { return (0, 0); };
    let Ok(start) = u16::try_from(scratch.len()) else { return (0, 0); };
    let mut len = 0u16;
    for s in view.iter().take(usize::from(u16::MAX - start)) {
        let (tag, value) = (s.tag.to_be_u32(), f32::from_bits(K::to_word(s.value)));
        hasher.update_u32(tag);
        hasher.update_u32(value.to_bits());
        scratch.push(NvFontSetting { tag, value });
        len += 1;
    }
    (if len == 0 { 0 } else { start }, len)
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub(super) fn build_text_run(
    store: &NodeStore, text_off: u32, text_len: u32, node_id: NodeId, style: &ResolvedTextStyle,
    background: Rgba, is_interactive: bool, hidden: bool, fonts: RunFontSettings,
) -> NvTextRun {
    let (ff_off, ff_len) = store.resources().text_res_byte_range(style.font_family);
    let mut run = style_text_run(style, ff_off, ff_len, fonts);
    run.font_family = style.font_family.raw();
    run.text_off = ArenaOffset(text_off);
    run.text_len = ByteLen(text_len);
    run.node_id = node_id;
    run.background = background.0;
    if is_interactive { run.run_flags |= TextRunFlags::INTERACTIVE; }
    if hidden {
        run.run_flags |= TextRunFlags::HIDDEN;
        // A line with its own color would show below text that does not.
        run.text_decoration = 0;
    }
    run
}
