//! Complete per-node standalone fast-lane modifier override bitmask ([`StyleOverrideMask`]).

use crate::ext::{STYLE_COLOR_BG, STYLE_COLOR_BORDER, STYLE_COLOR_TEXT};
use crate::mask::{
    LayoutExtMask, LayoutMask, StyleMask, E_DISPLAY, E_LAYOUT_TABLE_BITS, L_HEIGHT, L_WIDTH, S_BG,
    S_BORDER_COLOR, S_OPACITY, S_TEXT_COLOR, S_TYPO_BITS, S_VISUAL_BITS,
};

/// Standalone modifier override bit for `Transform` (`StyleOverrideMask::extra`).
pub const OVERRIDE_TRANSFORM: u64 = 1 << 0;
/// Standalone modifier override bit for `Responsive::show_on_*` (`StyleOverrideMask::extra`).
pub const OVERRIDE_SHOW_ON: u64 = 1 << 1;
/// Standalone modifier override bit for `Layout::flex_wrap`.
pub const OVERRIDE_FLEX_WRAP: u64 = 1 << 2;
/// Standalone modifier override bit for `Visual::overflow_x`.
pub const OVERRIDE_OVERFLOW_X: u64 = 1 << 3;
/// Standalone modifier override bit for `Visual::overflow_y`.
pub const OVERRIDE_OVERFLOW_Y: u64 = 1 << 4;
/// Standalone modifier override bit for `Visual::box_shadows`.
pub const OVERRIDE_BOX_SHADOWS: u64 = 1 << 5;
/// Standalone modifier override bit for `Visual::background_fill`.
pub const OVERRIDE_BACKGROUND_FILL: u64 = 1 << 6;
/// Standalone modifier override bit for `Typography::font_family`.
pub const OVERRIDE_FONT_FAMILY: u64 = 1 << 7;
/// Standalone modifier override bit for `Typography::line_height`.
pub const OVERRIDE_LINE_HEIGHT: u64 = 1 << 8;
/// Standalone modifier override bit for `Typography::font_weight`.
pub const OVERRIDE_FONT_WEIGHT: u64 = 1 << 9;
/// Standalone modifier override bit for `Typography::font_style`.
pub const OVERRIDE_FONT_STYLE: u64 = 1 << 10;
/// Standalone modifier override bit for `Typography::text_align`.
pub const OVERRIDE_TEXT_ALIGN: u64 = 1 << 11;
/// Standalone modifier override bit for `Typography::white_space`.
pub const OVERRIDE_WHITE_SPACE: u64 = 1 << 12;
/// Standalone modifier override bit for `Typography::overflow_wrap`.
pub const OVERRIDE_OVERFLOW_WRAP: u64 = 1 << 13;
/// Standalone modifier override bit for `Typography::text_decoration`.
pub const OVERRIDE_TEXT_DECORATION: u64 = 1 << 14;
/// Standalone modifier override bit for `Typography::user_select`.
pub const OVERRIDE_USER_SELECT: u64 = 1 << 15;
/// Standalone modifier override bit for `Scroll::overscroll_behavior_x`.
pub const OVERRIDE_OVERSCROLL_X: u64 = 1 << 16;
/// Standalone modifier override bit for `Scroll::overscroll_behavior_y`.
pub const OVERRIDE_OVERSCROLL_Y: u64 = 1 << 17;
/// Standalone modifier override bit for `Scroll::overflow_anchor`.
pub const OVERRIDE_OVERFLOW_ANCHOR: u64 = 1 << 18;
/// Standalone modifier override bit for `Interaction::cursor`.
pub const OVERRIDE_CURSOR: u64 = 1 << 19;
/// Standalone modifier override bit for `Interaction::capture_mode`.
pub const OVERRIDE_CAPTURE_MODE: u64 = 1 << 20;
/// Standalone modifier override bit for `Interaction::pointer_events`.
pub const OVERRIDE_POINTER_EVENTS: u64 = 1 << 21;
/// Standalone modifier override bit for unified `Responsive::style_rules`.
pub const OVERRIDE_STYLE_RULES: u64 = 1 << 22;
/// Standalone modifier override bit for `Interaction::is_peer`.
pub const OVERRIDE_IS_PEER: u64 = 1 << 23;
/// Standalone modifier override bit for `Responsive::selector_meta` `data-*` attributes.
pub const OVERRIDE_DATA_ATTRS: u64 = 1 << 24;
/// Standalone modifier override bit for `Responsive::selector_meta` named `group/<name>`.
pub const OVERRIDE_GROUP_NAME: u64 = 1 << 42;
/// Standalone modifier override bit for `Responsive::selector_meta` named `peer/<name>`.
pub const OVERRIDE_PEER_NAME: u64 = 1 << 43;
/// Combined override mask covering all `Responsive::selector_meta` sub-fields.
pub const OVERRIDE_SELECTOR_META: u64 =
    OVERRIDE_DATA_ATTRS | OVERRIDE_GROUP_NAME | OVERRIDE_PEER_NAME;
/// Standalone modifier override bit for `Interaction::touch_action`.
pub const OVERRIDE_TOUCH_ACTION: u64 = 1 << 25;
/// Standalone modifier override bit for the four `Interaction::hit_outset_*` sides.
pub const OVERRIDE_HIT_OUTSET: u64 = 1 << 35;
/// Standalone modifier override bit for `Typography::letter_spacing`.
pub const OVERRIDE_LETTER_SPACING: u64 = 1 << 26;
/// Standalone modifier override bit for `Responsive::anchor_name` / `AnchorFlags::SCOPE_ALL`
/// (anchor declaration and subtree anchor scoping).
pub const OVERRIDE_ANCHOR_DECL: u64 = 1 << 27;
/// Standalone modifier override bit for `Responsive::anchor_target` / `anchor_placement` /
/// `anchor_size_match` / `anchor_offset_px` / `AnchorFlags::{FLIP, SHIFT}` (anchor positioning).
pub const OVERRIDE_ANCHOR_POS: u64 = 1 << 28;
/// Combined override bits for all `Responsive::anchor_*` element-anchoring fields.
pub const OVERRIDE_ANCHOR: u64 = OVERRIDE_ANCHOR_DECL | OVERRIDE_ANCHOR_POS;
/// Standalone modifier override bit for `Visual::clip_path`.
pub const OVERRIDE_CLIP_PATH: u64 = 1 << 29;
/// Standalone modifier override bit for `Scroll::fading_edge_length`.
pub const OVERRIDE_FADING_EDGE_LENGTH: u64 = 1 << 30;
/// Standalone modifier override bit for `Typography::font_variations`.
pub const OVERRIDE_FONT_VARIATIONS: u64 = 1 << 31;
/// Standalone modifier override bit for `Interaction::is_group`.
pub const OVERRIDE_IS_GROUP: u64 = 1 << 32;
/// Standalone modifier override bit for `Typography::text_transform`.
pub const OVERRIDE_TEXT_TRANSFORM: u64 = 1 << 33;
/// Standalone modifier override bit for `Visual::border_shape`.
pub const OVERRIDE_BORDER_SHAPE: u64 = 1 << 34;
/// Standalone modifier override bit for `Scroll::scroll_snap_axis`.
pub const OVERRIDE_SCROLL_SNAP_AXIS: u64 = 1 << 36;
/// Standalone modifier override bit for `Scroll::scroll_snap_strictness`.
pub const OVERRIDE_SCROLL_SNAP_STRICTNESS: u64 = 1 << 37;
/// Standalone modifier override bit for `Scroll::scroll_padding_{top,right,bottom,left}`.
pub const OVERRIDE_SCROLL_PADDING: u64 = 1 << 38;
/// Standalone modifier override bit for `Layout::scroll_snap_align`.
pub const OVERRIDE_SCROLL_SNAP_ALIGN: u64 = 1 << 39;
/// Standalone modifier override bit for `Layout::scroll_snap_stop`.
pub const OVERRIDE_SCROLL_SNAP_STOP: u64 = 1 << 40;
/// Standalone modifier override bit for `Scroll::axes` (set by `ScrollProps::axes`).
pub const OVERRIDE_SCROLL_AXES: u64 = 1 << 41;
/// Standalone modifier override bit for `Visual::box_borders`.
pub const OVERRIDE_BOX_BORDERS: u64 = 1 << 44;
/// Standalone modifier override bit for `Visual::mix_blend_mode`.
pub const OVERRIDE_MIX_BLEND_MODE: u64 = 1 << 45;
/// Standalone modifier override bit for `Visual::mask_image`.
pub const OVERRIDE_MASK_IMAGE: u64 = 1 << 46;
/// Standalone modifier override bit for `Scroll::scrollbars`.
pub const OVERRIDE_SCROLLBARS: u64 = 1 << 47;
/// Standalone modifier ownership bit set whenever [`ScrollProps`] attaches a `Scroll` row,
/// preventing reactive style diffs from detaching or zeroing a `ScrollProps`-owned container.
pub const OVERRIDE_SCROLL_OWNED: u64 = 1 << 48;

/// Combined override bits for both overflow axes (`X | Y`).
pub const OVERRIDE_OVERFLOW_BOTH: u64 = OVERRIDE_OVERFLOW_X | OVERRIDE_OVERFLOW_Y;
/// Combined extra override bits affecting the `Layout` table.
pub const OVERRIDE_LAYOUT_EXTRA_BITS: u64 =
    OVERRIDE_FLEX_WRAP | OVERRIDE_SCROLL_SNAP_ALIGN | OVERRIDE_SCROLL_SNAP_STOP;
/// Combined extra override bits affecting the `Visual` table.
pub const OVERRIDE_VISUAL_EXTRA_BITS: u64 = OVERRIDE_OVERFLOW_X
    | OVERRIDE_OVERFLOW_Y
    | OVERRIDE_BOX_SHADOWS
    | OVERRIDE_BACKGROUND_FILL
    | OVERRIDE_CLIP_PATH
    | OVERRIDE_BORDER_SHAPE
    | OVERRIDE_BOX_BORDERS
    | OVERRIDE_MIX_BLEND_MODE
    | OVERRIDE_MASK_IMAGE;
/// Combined extra override bits affecting the `Typography` table.
pub const OVERRIDE_TYPO_EXTRA_BITS: u64 = OVERRIDE_FONT_FAMILY
    | OVERRIDE_LINE_HEIGHT
    | OVERRIDE_LETTER_SPACING
    | OVERRIDE_FONT_WEIGHT
    | OVERRIDE_FONT_STYLE
    | OVERRIDE_TEXT_ALIGN
    | OVERRIDE_WHITE_SPACE
    | OVERRIDE_OVERFLOW_WRAP
    | OVERRIDE_TEXT_DECORATION
    | OVERRIDE_TEXT_TRANSFORM
    | OVERRIDE_USER_SELECT
    | OVERRIDE_FONT_VARIATIONS;
/// Combined extra override bits affecting the `Scroll` table.
pub const OVERRIDE_SCROLL_EXTRA_BITS: u64 = OVERRIDE_SCROLLBARS
    | OVERRIDE_OVERSCROLL_X
    | OVERRIDE_OVERSCROLL_Y
    | OVERRIDE_OVERFLOW_ANCHOR
    | OVERRIDE_FADING_EDGE_LENGTH
    | OVERRIDE_SCROLL_SNAP_AXIS
    | OVERRIDE_SCROLL_SNAP_STRICTNESS
    | OVERRIDE_SCROLL_PADDING
    | OVERRIDE_SCROLL_AXES
    | OVERRIDE_SCROLL_OWNED;
/// Combined extra override bits affecting the `Interaction` table.
pub const OVERRIDE_INTERACTION_EXTRA_BITS: u64 = OVERRIDE_CURSOR
    | OVERRIDE_CAPTURE_MODE
    | OVERRIDE_TOUCH_ACTION
    | OVERRIDE_HIT_OUTSET
    | OVERRIDE_POINTER_EVENTS
    | OVERRIDE_IS_GROUP
    | OVERRIDE_IS_PEER;
/// Combined extra override bits affecting the `Responsive` table.
pub const OVERRIDE_RESPONSIVE_EXTRA_BITS: u64 =
    OVERRIDE_SHOW_ON | OVERRIDE_STYLE_RULES | OVERRIDE_SELECTOR_META | OVERRIDE_ANCHOR;

/// Maps `StyleMask` color bits (`S_BG | S_TEXT_COLOR | S_BORDER_COLOR`) to `STYLE_COLOR_*`.
#[inline]
pub const fn color_channels_from_style_mask(sm: u32) -> u8 {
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
pub const fn style_mask_from_color_channels(channels: u8) -> u32 {
    let mut sm = 0u32;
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

/// Typed 64-bit bitmask of extra standalone fast-lane modifier override bits (`OVERRIDE_*`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct ExtraOverrideMask(
    /// Raw `OVERRIDE_*` bit flags.
    pub u64,
);

impl ExtraOverrideMask {
    /// Empty mask with no extra override bits set.
    pub const EMPTY: Self = Self(0);

    /// Wraps raw `OVERRIDE_*` bit flags into an [`ExtraOverrideMask`].
    #[inline(always)]
    pub const fn from_bits(bits: u64) -> Self {
        Self(bits)
    }

    /// Returns the raw `u64` bit flags.
    #[inline(always)]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Returns `self` with `bits` set (`const fn`-friendly).
    #[inline(always)]
    pub const fn or_bits(self, bits: u64) -> Self {
        Self(self.0 | bits)
    }

    /// Returns `true` if no extra override bits are set.
    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Returns `true` if any bit in `bits` is set in `self`.
    #[inline(always)]
    pub const fn intersects(self, bits: u64) -> bool {
        (self.0 & bits) != 0
    }
}

/// Complete per-node standalone modifier override mask passed into [`crate::TypedStyle::apply_to_tx_with_prev`],
/// [`crate::TypedStyle::apply_to_tx_with_prev_and_overrides`], [`crate::TypedStyle::clear_diff_from`],
/// and [`crate::StyleExtension`].
///
/// Any field bit set in `StyleOverrideMask` is masked out (`& !override_bits`) in O(1) so reactive
/// `.style(...)` updates and clears never clobber standalone fast-lane modifiers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct StyleOverrideMask {
    /// Overridden core layout field bits.
    pub layout: LayoutMask,
    /// Overridden core visual/typography scalar bits.
    pub style: StyleMask,
    /// Overridden extended layout (grid, position, display, logical spacing) bits.
    pub layout_ext: LayoutExtMask,
    /// Overridden color channels (`STYLE_COLOR_BG | STYLE_COLOR_TEXT | STYLE_COLOR_BORDER`).
    pub color_channels: u8,
    /// Extra standalone modifier overrides (`OVERRIDE_*` bits covering every non-bitmask field).
    pub extra: u64,
}

impl StyleOverrideMask {
    /// Empty override mask blocking zero style fields.
    pub const EMPTY: Self = Self {
        layout: LayoutMask::EMPTY,
        style: StyleMask::EMPTY,
        layout_ext: LayoutExtMask::EMPTY,
        color_channels: 0,
        extra: 0,
    };

    /// Creates an empty [`StyleOverrideMask`].
    #[inline]
    pub const fn new() -> Self {
        Self::EMPTY
    }

    /// Returns `true` if no fields are masked as overridden.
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
    pub const fn effective_style_bits(&self) -> u32 {
        self.style.bits() | style_mask_from_color_channels(self.color_channels)
    }

    /// Effective `STYLE_COLOR_*` override bits, including any color bit marked via `style`.
    #[inline]
    pub const fn effective_color_channels(&self) -> u8 {
        self.color_channels | color_channels_from_style_mask(self.style.bits())
    }

    /// Returns `true` if any bit in `bits` is set in [`Self::extra`].
    #[inline]
    pub const fn has_extra(&self, bits: u64) -> bool {
        (self.extra & bits) != 0
    }

    /// Returns `true` if `Transform` is overridden by a standalone modifier.
    #[inline]
    pub const fn has_transform(&self) -> bool {
        (self.extra & OVERRIDE_TRANSFORM) != 0
    }

    /// Returns `true` if `show_on` is overridden by a standalone modifier.
    #[inline]
    pub const fn has_show_on(&self) -> bool {
        (self.extra & OVERRIDE_SHOW_ON) != 0
    }

    /// Returns `true` if any field targeting the `Layout` table is overridden.
    #[inline]
    pub const fn has_any_layout_table_override(&self) -> bool {
        !self.layout.is_empty()
            || (self.layout_ext.bits() & E_LAYOUT_TABLE_BITS) != 0
            || (self.extra & OVERRIDE_LAYOUT_EXTRA_BITS) != 0
    }

    /// Returns `true` if any field targeting the `Visual` table is overridden.
    #[inline]
    pub const fn has_any_visual_table_override(&self) -> bool {
        (self.effective_style_bits() & S_VISUAL_BITS) != 0
            || (self.extra & OVERRIDE_VISUAL_EXTRA_BITS) != 0
    }

    /// Returns `true` if any field targeting the `Typography` table is overridden.
    #[inline]
    pub const fn has_any_typography_table_override(&self) -> bool {
        (self.effective_style_bits() & S_TYPO_BITS) != 0
            || (self.extra & OVERRIDE_TYPO_EXTRA_BITS) != 0
    }

    /// Marks core `L_*` layout bits as overridden.
    #[inline]
    pub fn mark_layout(&mut self, bits: u32) -> &mut Self {
        self.layout |= bits;
        self
    }

    /// Marks extended `E_*` layout bits as overridden.
    #[inline]
    pub fn mark_layout_ext(&mut self, bits: u32) -> &mut Self {
        self.layout_ext |= bits;
        self
    }

    /// Marks core `S_*` style bits (and matching color channels) as overridden.
    #[inline]
    pub fn mark_style(&mut self, bits: u32) -> &mut Self {
        self.style |= bits;
        self.color_channels |= color_channels_from_style_mask(bits);
        self
    }

    /// Marks `STYLE_COLOR_*` channels (and matching `S_*` bits) as overridden.
    #[inline]
    pub fn mark_color_channels(&mut self, channels: u8) -> &mut Self {
        self.color_channels |= channels;
        self.style |= style_mask_from_color_channels(channels);
        self
    }

    /// Marks `OVERRIDE_*` extra bits as overridden.
    #[inline]
    pub fn mark_extra(&mut self, bits: u64) -> &mut Self {
        self.extra |= bits;
        self
    }

    /// Marks `Transform` as overridden.
    #[inline]
    pub fn mark_transform(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_TRANSFORM)
    }

    /// Marks `show_on` responsive visibility as overridden.
    #[inline]
    pub fn mark_show_on(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_SHOW_ON)
    }

    /// Marks `flex_wrap` as overridden.
    #[inline]
    pub fn mark_flex_wrap(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_FLEX_WRAP)
    }

    /// Marks `overflow_x` as overridden.
    #[inline]
    pub fn mark_overflow_x(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_OVERFLOW_X)
    }

    /// Marks `overflow_y` as overridden.
    #[inline]
    pub fn mark_overflow_y(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_OVERFLOW_Y)
    }

    /// Marks `box_shadows` as overridden.
    #[inline]
    pub fn mark_box_shadows(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_BOX_SHADOWS)
    }

    /// Marks `background_fill` as overridden.
    #[inline]
    pub fn mark_background_fill(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_BACKGROUND_FILL)
    }

    /// Marks `border_shape` as overridden.
    #[inline]
    pub fn mark_border_shape(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_BORDER_SHAPE)
    }

    /// Marks `box_borders` as overridden.
    #[inline]
    pub fn mark_box_borders(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_BOX_BORDERS)
    }

    /// Marks `mix_blend_mode` as overridden.
    #[inline]
    pub fn mark_mix_blend_mode(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_MIX_BLEND_MODE)
    }

    /// Marks `mask_image` as overridden.
    #[inline]
    pub fn mark_mask_image(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_MASK_IMAGE)
    }

    /// Marks `Scroll::scrollbars` as overridden.
    #[inline]
    pub fn mark_scrollbars(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_SCROLLBARS)
    }

    /// Marks `font_variations` as overridden.
    #[inline]
    pub fn mark_font_variations(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_FONT_VARIATIONS)
    }

    /// Marks `cursor` as overridden.
    #[inline]
    pub fn mark_cursor(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_CURSOR)
    }

    /// Marks `capture_mode` as overridden.
    #[inline]
    pub fn mark_capture_mode(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_CAPTURE_MODE)
    }

    /// Marks `touch_action` as overridden.
    #[inline]
    pub fn mark_touch_action(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_TOUCH_ACTION)
    }

    /// Marks `hit_outset` as overridden.
    #[inline]
    pub fn mark_hit_outset(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_HIT_OUTSET)
    }

    /// Marks `pointer_events` as overridden.
    #[inline]
    pub fn mark_pointer_events(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_POINTER_EVENTS)
    }

    /// Marks unified `Responsive::style_rules` as overridden.
    #[inline]
    pub fn mark_style_rules(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_STYLE_RULES)
    }

    /// Marks `Interaction::is_group` as overridden.
    #[inline]
    pub fn mark_is_group(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_IS_GROUP)
    }

    /// Marks `Interaction::is_peer` as overridden.
    #[inline]
    pub fn mark_is_peer(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_IS_PEER)
    }

    /// Marks `Responsive::selector_meta` as overridden.
    #[inline]
    pub fn mark_selector_meta(&mut self) -> &mut Self {
        self.mark_extra(OVERRIDE_SELECTOR_META)
    }

    /// Marks `width` as overridden.
    #[inline]
    pub fn mark_width(&mut self) -> &mut Self {
        self.mark_layout(L_WIDTH)
    }

    /// Marks `height` as overridden.
    #[inline]
    pub fn mark_height(&mut self) -> &mut Self {
        self.mark_layout(L_HEIGHT)
    }

    /// Marks `display` as overridden.
    #[inline]
    pub fn mark_display(&mut self) -> &mut Self {
        self.mark_layout_ext(E_DISPLAY)
    }

    /// Marks `opacity` as overridden.
    #[inline]
    pub fn mark_opacity(&mut self) -> &mut Self {
        self.mark_style(S_OPACITY)
    }

    /// Marks background color channel as overridden.
    #[inline]
    pub fn mark_bg(&mut self) -> &mut Self {
        self.mark_color_channels(STYLE_COLOR_BG)
    }

    /// Marks foreground text color channel as overridden.
    #[inline]
    pub fn mark_color(&mut self) -> &mut Self {
        self.mark_color_channels(STYLE_COLOR_TEXT)
    }

    /// Marks border color channel as overridden.
    #[inline]
    pub fn mark_border_color(&mut self) -> &mut Self {
        self.mark_color_channels(STYLE_COLOR_BORDER)
    }

    /// Bitwise-ORs all override bits from `other` into `self`.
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
