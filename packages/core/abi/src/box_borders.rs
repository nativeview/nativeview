//! Single-sourced wire layout constants for `nv.res.box_borders` (`Visual::box_borders`),
//! shared across Rust and every generated host ABI binding (C/C++, Swift, Java, Kotlin, Dart, TS).
//!
//! ## Wire Layout (`[u32]`)
//!
//! - Word `0`: `flags: u32`:
//!   - bits `0..4`: `SIDE_WIDTH_MASK` (bit 0 = Top, 1 = Right, 2 = Bottom, 3 = Left)
//!   - bits `4..8`: `SIDE_COLOR_MASK` (bit 4 = Top, 5 = Right, 6 = Bottom, 7 = Left)
//!   - bits `8..12`: `SIDE_STYLE_MASK` (bit 8 = Top, 9 = Right, 10 = Bottom, 11 = Left)
//!   - bit `12`: `FLAG_RING_WIDTH`
//!   - bit `13`: `FLAG_RING_COLOR`
//!   - bit `14`: `FLAG_RING_OFFSET_WIDTH`
//!   - bit `15`: `FLAG_RING_OFFSET_COLOR`
//!   - bit `16`: `FLAG_RING_INSET_SET`
//!   - bit `17`: `FLAG_RING_INSET` (only valid when bit 16 is set)
//!   - bit `18`: `FLAG_LOGICAL_INLINE` (Left slot = inline-start, Right slot = inline-end; swapped in RTL)
//!   - bit `19`: `FLAG_HAS_SEMANTIC_SLOTS` (trailing 3 words with 6 packed `u16` `SemanticColorSlot`s)
//!   - bits `20..32`: per-side `BorderStyle` discriminants (`0..=4`, 3 bits per side: Top `20..23`,
//!     Right `23..26`, Bottom `26..29`, Left `29..32`)
//! - Optional Sides section (`8` words when `(flags & ANY_SIDE_MASK) != 0`):
//!   - words `+0..+4`: `widths[0..4]` (`f32` bits, finite `>= 0.0`; `0` when side width bit unset)
//!   - words `+4..+8`: `colors[0..4]` (packed RGBA8888 `u32`; `0` when side color bit unset)
//! - Optional Ring section (`4` words when `(flags & RING_ANY_MASK) != 0`):
//!   - word `+0`: `ring_width` (`f32` bits, finite `>= 0.0`; `0` when `FLAG_RING_WIDTH` unset)
//!   - word `+1`: `ring_color` (packed RGBA8888 `u32`; `0` when `FLAG_RING_COLOR` unset)
//!   - word `+2`: `ring_offset_width` (`f32` bits, finite `>= 0.0`; `0` when `FLAG_RING_OFFSET_WIDTH` unset)
//!   - word `+3`: `ring_offset_color` (packed RGBA8888 `u32`; `0` when `FLAG_RING_OFFSET_COLOR` unset)
//! - Optional Semantic Slots section (`3` words when `(flags & FLAG_HAS_SEMANTIC_SLOTS) != 0`):
//!   - word `+0`: `top_slot | (right_slot << 16)`
//!   - word `+1`: `bottom_slot | (left_slot << 16)`
//!   - word `+2`: `ring_slot | (ring_offset_slot << 16)`
//! - Optional Dash Pattern section (`3` trailing words when trailing extra words is `3` or `5`):
//!   - word `+0`: `on` (`f32` bits, finite `>= 0.0`, no `-0.0`)
//!   - word `+1`: `off` (`f32` bits, finite `>= 0.0`, no `-0.0`; `on + off` finite and `> 0.0`)
//!   - word `+2`: `(cap & 0x3) | ((align & 0x1) << 2)` (`cap <= 2`, `align <= 1`, bits `3..32 == 0`)
//! - Optional Edge Stripe section (`2` trailing words when trailing extra words is `2` or `5`;
//!   placed after Dash Pattern when both are present):
//!   - word `+0`: `rgba` (packed RGBA8888 `u32`)
//!   - word `+1`: `(side & 0x7) | ((sem_slot & 0xFF) << 3) | ((width_hundredths & 0xFFFF) << 11)`
//!     (`side <= 5`, `sem_slot < SEMANTIC_COLOR_COUNT || sem_slot == 255`, `width_hundredths >= 1`,
//!     bits `27..32 == 0`)
//!
//! Trailing extra words beyond `base_words = header + sides + ring + semantic` are strictly
//! unambiguous: `0` (none), `2` (`EdgeStripe`), `3` (`DashPattern`), `5` (`DashPattern` +
//! `EdgeStripe`). Any other trailing count is rejected as invalid wire data.

use nativeview_abi_macros::abi_consts;

const _: () = assert!(crate::SEMANTIC_COLOR_COUNT <= 254);

abi_consts! {
    pub(crate) const BOX_BORDERS_CONSTS;

    /// Side index for the top border edge.
    pub const NV_BOX_BORDERS_SIDE_TOP: u32 = 0;
    /// Side index for the right (or inline-end when `LOGICAL_INLINE`) border edge.
    pub const NV_BOX_BORDERS_SIDE_RIGHT: u32 = 1;
    /// Side index for the bottom border edge.
    pub const NV_BOX_BORDERS_SIDE_BOTTOM: u32 = 2;
    /// Side index for the left (or inline-start when `LOGICAL_INLINE`) border edge.
    pub const NV_BOX_BORDERS_SIDE_LEFT: u32 = 3;
    /// Bit shift of the 4-bit per-side explicit width mask in header word 0 (`bits 0..4`).
    pub const NV_BOX_BORDERS_SIDE_WIDTH_SHIFT: u32 = 0;
    /// Bit shift of the 4-bit per-side explicit color mask in header word 0 (`bits 4..8`).
    pub const NV_BOX_BORDERS_SIDE_COLOR_SHIFT: u32 = 4;
    /// Bit shift of the 4-bit per-side explicit style mask in header word 0 (`bits 8..12`).
    pub const NV_BOX_BORDERS_SIDE_STYLE_SHIFT: u32 = 8;
    /// Mask of the 4 per-side explicit width presence bits (`bits 0..4`).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_SIDE_WIDTH_MASK: u32 = 0x0000_000F;
    /// Mask of the 4 per-side explicit color presence bits (`bits 4..8`).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_SIDE_COLOR_MASK: u32 = 0x0000_00F0;
    /// Mask of the 4 per-side explicit style presence bits (`bits 8..12`).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_SIDE_STYLE_MASK: u32 = 0x0000_0F00;
    /// Combined mask of all 12 per-side presence bits (`bits 0..12`); non-zero gates the 8-word sides section.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_ANY_SIDE_MASK: u32 = 0x0000_0FFF;
    /// Header flag: ring stroke width is explicitly specified.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_FLAG_RING_WIDTH: u32 = 1 << 12;
    /// Header flag: ring stroke color is explicitly specified.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_FLAG_RING_COLOR: u32 = 1 << 13;
    /// Header flag: ring offset width is explicitly specified.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH: u32 = 1 << 14;
    /// Header flag: ring offset color is explicitly specified.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR: u32 = 1 << 15;
    /// Header flag: ring inset polarity (`NV_BOX_BORDERS_FLAG_RING_INSET`) is explicitly specified.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_FLAG_RING_INSET_SET: u32 = 1 << 16;
    /// Header flag: ring paints inset inside the border box (`ring-inset`; requires `FLAG_RING_INSET_SET`).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_FLAG_RING_INSET: u32 = 1 << 17;
    /// Header flag: Left/Right side slots encode logical inline-start/inline-end (swap under RTL).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_FLAG_LOGICAL_INLINE: u32 = 1 << 18;
    /// Header flag: trailing 3-word semantic color slot section is present.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS: u32 = 1 << 19;
    /// Combined mask of all 5 ring-section presence flags (`bits 12..17`); non-zero gates the 4-word ring section.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_RING_ANY_MASK: u32 = 0x0001_F000;
    /// Base bit shift of the 4 × 3-bit per-side `BorderStyle` discriminants (`bits 20..32`).
    pub const NV_BOX_BORDERS_STYLE_BITS_SHIFT: u32 = 20;
    /// Bit width of each side's packed `BorderStyle` discriminant.
    pub const NV_BOX_BORDERS_STYLE_BITS_PER_SIDE: u32 = 3;
    /// 3-bit mask for extracting one side's packed `BorderStyle` discriminant.
    pub const NV_BOX_BORDERS_STYLE_MASK: u32 = 0x7;
    /// Largest valid `BorderStyle` discriminant (`0=Solid, 1=Dashed, 2=Dotted, 3=Double, 4=None`).
    pub const NV_BOX_BORDERS_BORDER_STYLE_MAX: u32 = 4;
    /// Number of header words at the start of an `nv.res.box_borders` payload.
    pub const NV_BOX_BORDERS_HEADER_WORDS: u32 = 1;
    /// Number of words in the optional per-side borders section (`4 widths + 4 colors`).
    pub const NV_BOX_BORDERS_SIDES_WORDS: u32 = 8;
    /// Number of words in the optional focus/accent ring section (`width, color, offset_width, offset_color`).
    pub const NV_BOX_BORDERS_RING_WORDS: u32 = 4;
    /// Number of words in the optional trailing semantic color slot section (`6 × u16`).
    pub const NV_BOX_BORDERS_SEMANTIC_WORDS: u32 = 3;
    /// Number of words in the optional trailing custom dash pattern section (`on, off, meta`).
    pub const NV_BOX_BORDERS_DASH_WORDS: u32 = 3;
    /// Number of words in the optional trailing accent edge stripe section (`rgba, meta`).
    pub const NV_BOX_BORDERS_STRIPE_WORDS: u32 = 2;
    /// Maximum word count of a valid `nv.res.box_borders` payload (`1 + 8 + 4 + 3 + 3 + 2 = 21`).
    pub const NV_BOX_BORDERS_MAX_WORDS: u32 = 21;
    /// `EdgeStripe` side: physical top edge (`0`).
    pub const NV_EDGE_STRIPE_SIDE_TOP: u32 = 0;
    /// `EdgeStripe` side: physical right edge (`1`).
    pub const NV_EDGE_STRIPE_SIDE_RIGHT: u32 = 1;
    /// `EdgeStripe` side: physical bottom edge (`2`).
    pub const NV_EDGE_STRIPE_SIDE_BOTTOM: u32 = 2;
    /// `EdgeStripe` side: physical left edge (`3`).
    pub const NV_EDGE_STRIPE_SIDE_LEFT: u32 = 3;
    /// `EdgeStripe` side: logical inline-start edge (`4`; physical Left in LTR, Right in RTL).
    pub const NV_EDGE_STRIPE_SIDE_START: u32 = 4;
    /// `EdgeStripe` side: logical inline-end edge (`5`; physical Right in LTR, Left in RTL).
    pub const NV_EDGE_STRIPE_SIDE_END: u32 = 5;
    /// Largest valid `EdgeStripeSide` discriminant (`5`).
    pub const NV_EDGE_STRIPE_SIDE_MAX: u32 = 5;
    /// Bit shift of `EdgeStripeSide` in the packed stripe metadata word (`bits 0..3`).
    pub const NV_BOX_BORDERS_STRIPE_SIDE_SHIFT: u32 = 0;
    /// 3-bit mask extracting `EdgeStripeSide` from the packed stripe metadata word (`bits 0..3`).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_STRIPE_SIDE_MASK: u32 = 0x7;
    /// Bit shift of the 8-bit `SemanticColor` role slot in the packed stripe metadata word (`bits 3..11`).
    pub const NV_BOX_BORDERS_STRIPE_SEM_SHIFT: u32 = 3;
    /// 8-bit mask extracting the stripe semantic color slot after shifting right (`bits 3..11`).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_STRIPE_SEM_MASK: u32 = 0xFF;
    /// Sentinel value (`255`) indicating no semantic color binding on an `EdgeStripe`.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_STRIPE_SEM_NONE: u32 = 0xFF;
    /// Bit shift of `width_hundredths` (`u16` in `0.01 px` units) in the packed stripe metadata word (`bits 11..27`).
    pub const NV_BOX_BORDERS_STRIPE_WIDTH_SHIFT: u32 = 11;
    /// 16-bit mask extracting `width_hundredths` after shifting right (`bits 11..27`).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_STRIPE_WIDTH_MASK: u32 = 0xFFFF;
    /// Combined mask of all defined bits in the packed stripe metadata word (`bits 0..27`; upper 5 bits must be `0`).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_STRIPE_USED_MASK: u32 = 0x07FF_FFFF;
    /// `DashPattern` stroke endcap: flat butt cap (`0`, default).
    pub const NV_STROKE_CAP_BUTT: u32 = 0;
    /// `DashPattern` stroke endcap: semicircular round cap (`1`).
    pub const NV_STROKE_CAP_ROUND: u32 = 1;
    /// `DashPattern` stroke endcap: projecting square cap (`2`).
    pub const NV_STROKE_CAP_SQUARE: u32 = 2;
    /// Largest valid `StrokeCap` discriminant (`2`).
    pub const NV_STROKE_CAP_MAX: u32 = 2;
    /// `DashPattern` perimeter alignment: raw unadjusted intervals (`0`, default).
    pub const NV_DASH_ALIGN_RAW: u32 = 0;
    /// `DashPattern` perimeter alignment: evenly scaled to an integer dash count around the perimeter (`1`).
    pub const NV_DASH_ALIGN_EVEN: u32 = 1;
    /// Largest valid `DashAlign` discriminant (`1`).
    pub const NV_DASH_ALIGN_MAX: u32 = 1;
    /// Bit mask extracting `StrokeCap` from the packed dash metadata word (`bits 0..2`).
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_DASH_CAP_MASK: u32 = 0x3;
    /// Bit shift of `DashAlign` in the packed dash metadata word (`bit 2`).
    pub const NV_BOX_BORDERS_DASH_ALIGN_SHIFT: u32 = 2;
    /// 1-bit mask extracting `DashAlign` after shifting right by `NV_BOX_BORDERS_DASH_ALIGN_SHIFT`.
    #[nativeview_abi(hex)]
    pub const NV_BOX_BORDERS_DASH_ALIGN_MASK: u32 = 0x1;
    /// Number of semantic color palette slots (`SemanticColor::COUNT`, valid role indices are `0..COUNT`).
    pub const NV_SEMANTIC_COLOR_COUNT: u32 = crate::SEMANTIC_COLOR_COUNT as u32;
    /// Bit mask extracting the 7-bit role index from a packed 16-bit `SemanticColorSlot`.
    #[nativeview_abi(hex)]
    pub const NV_SEMANTIC_SLOT_ROLE_MASK: u32 = 0x007F;
    /// Bit flag indicating a multiplicative alpha byte in bits `8..16` of a `SemanticColorSlot`.
    #[nativeview_abi(hex)]
    pub const NV_SEMANTIC_SLOT_ALPHA_FLAG: u32 = 0x0080;
    /// Raw 16-bit sentinel for an unbound `SemanticColorSlot::NONE` (`0x007F`).
    #[nativeview_abi(hex)]
    pub const NV_SEMANTIC_SLOT_NONE_RAW: u32 = 0x007F;
    /// Minimum border/outline width in tenths of a logical pixel (`15` = `1.5px`) required to render
    /// twin lines for `BorderStyle::Double` (thinner widths fall back to a solid stroke).
    pub const NV_BORDER_DOUBLE_MIN_WIDTH_TENTHS: u32 = 15;
}
