//! Complete per-node standalone fast-lane modifier override bitmask ([`StyleOverrideMask`]).

use crate::ext::{STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
use crate::mask::{
    LayoutExtMask, LayoutMask, StyleMask, E_DISPLAY, E_LAYOUT_TABLE_BITS, L_HEIGHT, L_WIDTH, S_BG,
    S_BORDER_COLOR, S_OPACITY, S_TEXT_COLOR, S_TYPO_BITS, S_VISUAL_BITS,
};

/// Standalone modifier override bit for `Transform` (`StyleOverrideMask::extra`).
pub const OVERRIDE_TRANSFORM: u32 = 1 << 0;
/// Standalone modifier override bit for `Responsive::show_on_*` (`StyleOverrideMask::extra`).
pub const OVERRIDE_SHOW_ON: u32 = 1 << 1;
/// Standalone modifier override bit for `Layout::flex_wrap`.
pub const OVERRIDE_FLEX_WRAP: u32 = 1 << 2;
/// Standalone modifier override bit for `Visual::overflow_x`.
pub const OVERRIDE_OVERFLOW_X: u32 = 1 << 3;
/// Standalone modifier override bit for `Visual::overflow_y`.
pub const OVERRIDE_OVERFLOW_Y: u32 = 1 << 4;
/// Standalone modifier override bit for `Visual::box_shadows`.
pub const OVERRIDE_BOX_SHADOWS: u32 = 1 << 5;
/// Standalone modifier override bit for `Visual::background_fill`.
pub const OVERRIDE_BACKGROUND_FILL: u32 = 1 << 6;
/// Standalone modifier override bit for `Typography::font_family`.
pub const OVERRIDE_FONT_FAMILY: u32 = 1 << 7;
/// Standalone modifier override bit for `Typography::line_height`.
pub const OVERRIDE_LINE_HEIGHT: u32 = 1 << 8;
/// Standalone modifier override bit for `Typography::font_weight`.
pub const OVERRIDE_FONT_WEIGHT: u32 = 1 << 9;
/// Standalone modifier override bit for `Typography::font_style`.
pub const OVERRIDE_FONT_STYLE: u32 = 1 << 10;
/// Standalone modifier override bit for `Typography::text_align`.
pub const OVERRIDE_TEXT_ALIGN: u32 = 1 << 11;
/// Standalone modifier override bit for `Typography::white_space`.
pub const OVERRIDE_WHITE_SPACE: u32 = 1 << 12;
/// Standalone modifier override bit for `Typography::overflow_wrap`.
pub const OVERRIDE_OVERFLOW_WRAP: u32 = 1 << 13;
/// Standalone modifier override bit for `Typography::text_decoration`.
pub const OVERRIDE_TEXT_DECORATION: u32 = 1 << 14;
/// Standalone modifier override bit for `Typography::user_select`.
pub const OVERRIDE_USER_SELECT: u32 = 1 << 15;
/// Standalone modifier override bit for `Scroll::overscroll_behavior_x`.
pub const OVERRIDE_OVERSCROLL_X: u32 = 1 << 16;
/// Standalone modifier override bit for `Scroll::overscroll_behavior_y`.
pub const OVERRIDE_OVERSCROLL_Y: u32 = 1 << 17;
/// Standalone modifier override bit for `Scroll::overflow_anchor`.
pub const OVERRIDE_OVERFLOW_ANCHOR: u32 = 1 << 18;
/// Standalone modifier override bit for `Interaction::cursor`.
pub const OVERRIDE_CURSOR: u32 = 1 << 19;
/// Standalone modifier override bit for `Interaction::capture_mode`.
pub const OVERRIDE_CAPTURE_MODE: u32 = 1 << 20;
/// Standalone modifier override bit for `Interaction::pointer_events`.
pub const OVERRIDE_POINTER_EVENTS: u32 = 1 << 21;
/// Standalone modifier override bit for `Interaction::state_rules`.
pub const OVERRIDE_STATE_RULES: u32 = 1 << 22;
/// Standalone modifier override bit for `Responsive::rules`.
pub const OVERRIDE_RESPONSIVE: u32 = 1 << 23;
/// Standalone modifier override bit for `Responsive::container_rules`.
pub const OVERRIDE_CONTAINER_RULES: u32 = 1 << 24;
/// Standalone modifier override bit for `Interaction::touch_action`.
pub const OVERRIDE_TOUCH_ACTION: u32 = 1 << 25;

pub const OVERRIDE_OVERFLOW_BOTH: u32 = OVERRIDE_OVERFLOW_X | OVERRIDE_OVERFLOW_Y;
pub const OVERRIDE_LAYOUT_EXTRA_BITS: u32 = OVERRIDE_FLEX_WRAP;
pub const OVERRIDE_VISUAL_EXTRA_BITS: u32 =
    OVERRIDE_OVERFLOW_X | OVERRIDE_OVERFLOW_Y | OVERRIDE_BOX_SHADOWS | OVERRIDE_BACKGROUND_FILL;
pub const OVERRIDE_TYPO_EXTRA_BITS: u32 = OVERRIDE_FONT_FAMILY
    | OVERRIDE_LINE_HEIGHT
    | OVERRIDE_FONT_WEIGHT
    | OVERRIDE_FONT_STYLE
    | OVERRIDE_TEXT_ALIGN
    | OVERRIDE_WHITE_SPACE
    | OVERRIDE_OVERFLOW_WRAP
    | OVERRIDE_TEXT_DECORATION
    | OVERRIDE_USER_SELECT;
pub const OVERRIDE_SCROLL_EXTRA_BITS: u32 =
    OVERRIDE_OVERSCROLL_X | OVERRIDE_OVERSCROLL_Y | OVERRIDE_OVERFLOW_ANCHOR;
pub const OVERRIDE_INTERACTION_EXTRA_BITS: u32 =
    OVERRIDE_CURSOR
        | OVERRIDE_CAPTURE_MODE
        | OVERRIDE_TOUCH_ACTION
        | OVERRIDE_POINTER_EVENTS
        | OVERRIDE_STATE_RULES;
pub const OVERRIDE_RESPONSIVE_EXTRA_BITS: u32 =
    OVERRIDE_SHOW_ON | OVERRIDE_RESPONSIVE | OVERRIDE_CONTAINER_RULES;

/// Maps `StyleMask` color bits (`S_BG | S_TEXT_COLOR | S_BORDER_COLOR`) to `STYLE_COLOR_*`.
#[inline]
pub const fn color_channels_from_style_mask(sm: u16) -> u8 {
    let mut ch = 0u8;
    if sm & S_BG != 0 {
        ch |= STYLE_COLOR_BG;
    }
    if sm & S_TEXT_COLOR != 0 {
        ch |= STYLE_COLOR_TEXT;
    }
    if sm & S_BORDER_COLOR != 0 {
        ch |= STYLE_COLOR_BORDER;
    }
    ch
}

/// Maps `STYLE_COLOR_*` channel bits to `StyleMask` color bits (`S_BG | S_TEXT_COLOR | S_BORDER_COLOR`).
#[inline]
pub const fn style_mask_from_color_channels(channels: u8) -> u16 {
    let mut sm = 0u16;
    if channels & STYLE_COLOR_BG != 0 {
        sm |= S_BG;
    }
    if channels & STYLE_COLOR_TEXT != 0 {
        sm |= S_TEXT_COLOR;
    }
    if channels & STYLE_COLOR_BORDER != 0 {
        sm |= S_BORDER_COLOR;
    }
    sm
}

/// Complete per-node standalone modifier override mask passed into [`crate::TypedStyle::apply_to_tx_with_prev`],
/// [`crate::TypedStyle::apply_to_tx_with_prev_and_overrides`], [`crate::TypedStyle::clear_diff_from`],
/// and [`crate::StyleExtension`].
///
/// Any field bit set in `StyleOverrideMask` is masked out (`& !override_bits`) in O(1) so reactive
/// `.style(...)` updates and clears never clobber standalone fast-lane modifiers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct StyleOverrideMask {
    pub layout: LayoutMask,
    pub style: StyleMask,
    pub layout_ext: LayoutExtMask,
    /// Overridden color channels (`STYLE_COLOR_BG | STYLE_COLOR_TEXT | STYLE_COLOR_BORDER`).
    pub color_channels: u8,
    /// Extra standalone modifier overrides (`OVERRIDE_*` bits covering every non-bitmask field).
    pub extra: u32,
}

impl StyleOverrideMask {
    pub const EMPTY: Self = Self {
        layout: LayoutMask::EMPTY,
        style: StyleMask::EMPTY,
        layout_ext: LayoutExtMask::EMPTY,
        color_channels: 0,
        extra: 0,
    };

    #[inline]
    pub const fn new() -> Self {
        Self::EMPTY
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.layout.is_empty()
            && self.style.is_empty()
            && self.layout_ext.is_empty()
            && self.color_channels == 0
            && self.extra == 0
    }

    /// Effective `StyleMask` override bits, including any color channel marked via `color_channels`.
    #[inline]
    pub const fn effective_style_bits(&self) -> u16 {
        self.style.bits() | style_mask_from_color_channels(self.color_channels)
    }

    /// Effective `STYLE_COLOR_*` override bits, including any color bit marked via `style`.
    #[inline]
    pub const fn effective_color_channels(&self) -> u8 {
        self.color_channels | color_channels_from_style_mask(self.style.bits())
    }

    #[inline]
    pub const fn has_extra(&self, bits: u32) -> bool {
        (self.extra & bits) != 0
    }

    #[inline]
    pub const fn has_transform(&self) -> bool {
        (self.extra & OVERRIDE_TRANSFORM) != 0
    }

    #[inline]
    pub const fn has_show_on(&self) -> bool {
        (self.extra & OVERRIDE_SHOW_ON) != 0
    }

    #[inline]
    pub const fn has_any_layout_table_override(&self) -> bool {
        !self.layout.is_empty()
            || (self.layout_ext.bits() & E_LAYOUT_TABLE_BITS) != 0
            || (self.extra & OVERRIDE_LAYOUT_EXTRA_BITS) != 0
    }

    #[inline]
    pub const fn has_any_visual_table_override(&self) -> bool {
        (self.effective_style_bits() & S_VISUAL_BITS) != 0
            || (self.extra & OVERRIDE_VISUAL_EXTRA_BITS) != 0
    }

    #[inline]
    pub const fn has_any_typography_table_override(&self) -> bool {
        (self.effective_style_bits() & S_TYPO_BITS) != 0
            || (self.extra & OVERRIDE_TYPO_EXTRA_BITS) != 0
    }

    #[inline]
    pub fn mark_layout(&mut self, bits: u32) -> &mut Self {
        self.layout |= bits;
        self
    }

    #[inline]
    pub fn mark_layout_ext(&mut self, bits: u32) -> &mut Self {
        self.layout_ext |= bits;
        self
    }

    #[inline]
    pub fn mark_style(&mut self, bits: u16) -> &mut Self {
        self.style |= bits;
        self.color_channels |= color_channels_from_style_mask(bits);
        self
    }

    #[inline]
    pub fn mark_color_channels(&mut self, channels: u8) -> &mut Self {
        self.color_channels |= channels;
        self.style |= style_mask_from_color_channels(channels);
        self
    }

    #[inline]
    pub fn mark_extra(&mut self, bits: u32) -> &mut Self {
        self.extra |= bits;
        self
    }

    #[inline]
    pub fn mark_transform(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_TRANSFORM)
    }

    #[inline]
    pub fn mark_show_on(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_SHOW_ON)
    }

    #[inline]
    pub fn mark_flex_wrap(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_FLEX_WRAP)
    }

    #[inline]
    pub fn mark_overflow_x(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_OVERFLOW_X)
    }

    #[inline]
    pub fn mark_overflow_y(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_OVERFLOW_Y)
    }

    #[inline]
    pub fn mark_box_shadows(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_BOX_SHADOWS)
    }

    #[inline]
    pub fn mark_background_fill(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_BACKGROUND_FILL)
    }

    #[inline]
    pub fn mark_cursor(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_CURSOR)
    }

    #[inline]
    pub fn mark_capture_mode(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_CAPTURE_MODE)
    }

    #[inline]
    pub fn mark_touch_action(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_TOUCH_ACTION)
    }

    #[inline]
    pub fn mark_pointer_events(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_POINTER_EVENTS)
    }

    #[inline]
    pub fn mark_state_rules(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_STATE_RULES)
    }

    #[inline]
    pub fn mark_responsive(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_RESPONSIVE)
    }

    #[inline]
    pub fn mark_container_rules(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_CONTAINER_RULES)
    }

    #[inline]
    pub fn mark_width(&mut self) -> &mut Self {
        self.mark_layout(L_WIDTH)
    }

    #[inline]
    pub fn mark_height(&mut self) -> &mut Self {
        self.mark_layout(L_HEIGHT)
    }

    #[inline]
    pub fn mark_display(&mut self) -> &mut Self {
        self.mark_layout_ext(E_DISPLAY)
    }

    #[inline]
    pub fn mark_opacity(&mut self) -> &mut Self {
        self.mark_style(S_OPACITY)
    }

    #[inline]
    pub fn mark_bg(&mut self) -> &mut Self {
        self.mark_color_channels(STYLE_COLOR_BG)
    }

    #[inline]
    pub fn mark_color(&mut self) -> &mut Self {
        self.mark_color_channels(STYLE_COLOR_TEXT)
    }

    #[inline]
    pub fn mark_border_color(&mut self) -> &mut Self {
        self.mark_color_channels(STYLE_COLOR_BORDER)
    }

    #[inline]
    pub fn merge(&mut self, other: &Self) -> &mut Self {
        self.layout |= other.layout;
        self.style |= other.style;
        self.layout_ext |= other.layout_ext;
        self.color_channels |= other.color_channels;
        self.extra |= other.extra;
        self
    }
}
