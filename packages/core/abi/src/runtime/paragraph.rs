//! Multi-run inline attributed paragraph ABI records (`NvTextRun`, `NvParagraphSpan`,
//! `NvTextParagraphView`) published zero-copy on [`super::NvSceneView`] and passed to
//! [`super::NvRuntimeMeasureParagraphFn`] / [`super::NvRuntimeHitTestParagraphFn`].

use core::mem::{align_of, size_of};
use core::ops::{BitOr, BitOrAssign};

use nativeview_abi_macros::NvAbi;

use crate::id::{ArenaOffset, ByteLen, NodeId};
use crate::value::NvStrSlice;

nativeview_abi_macros::abi_consts! {
    pub(super) const PARAGRAPH_CONSTS;

    /// Sentinel value in `NvSceneView::node_to_paragraph` meaning the node is not a paragraph root.
    #[nativeview_abi(hex)]
    pub const NV_PARAGRAPH_NONE: u32 = u32::MAX;
    /// `NvParagraphSpan::flags`: text slice lives zero-copy in `NvSceneView::text_slab`.
    pub const NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB: u8 = 1 << 0;
    /// `NvParagraphSpan::flags`: at least one run has `INTERACTIVE` (gates per-run hit-testing).
    pub const NV_PARAGRAPH_FLAG_HAS_INTERACTIVE_RUNS: u8 = 1 << 1;
    /// `NvParagraphSpan::flags`: paragraph has `run_len > 1` or non-trivial run background/decoration.
    pub const NV_PARAGRAPH_FLAG_MULTI_STYLE: u8 = 1 << 2;
    /// `NvParagraphSpan::flags`: at least one run is an inline widget placeholder (`NV_TEXT_RUN_FLAG_PLACEHOLDER`).
    pub const NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS: u8 = 1 << 3;
    /// `NvTextRun::run_flags`: run is a U+FFFC inline embedded widget box placeholder (`Display::InlineBlock` / `InlineFlex`); `font_size` = outer width, `line_height` = outer height, `line_height_unit` = `VerticalAlign`, `node_id` = widget `NodeId`.
    pub const NV_TEXT_RUN_FLAG_PLACEHOLDER: u8 = 1 << 0;
    /// `NvTextRun::run_flags`: run has an inline `Interaction` listener/cursor/`StateRules` or interactive ARIA role inside its paragraph.
    pub const NV_TEXT_RUN_FLAG_INTERACTIVE: u8 = 1 << 1;
    /// `NvTextRun::run_flags`: run has `white_space` = `NoWrap` or `Pre`.
    pub const NV_TEXT_RUN_FLAG_NOWRAP: u8 = 1 << 2;
    /// `NvTextRun::run_flags`: run has `Visibility::Hidden` (occupies layout space, skipped during paint).
    pub const NV_TEXT_RUN_FLAG_HIDDEN: u8 = 1 << 3;
    /// `NvTextRun::text_decoration_set`: the lines have a color of their own.
    pub const NV_TEXT_DECORATION_SET_COLOR: u8 = 1 << 0;
    /// `NvTextRun::text_decoration_set`: the lines have a thickness in points.
    pub const NV_TEXT_DECORATION_SET_THICKNESS: u8 = 1 << 1;
    /// `NvTextRun::text_decoration_set`: the underline has an offset in points.
    pub const NV_TEXT_DECORATION_SET_OFFSET: u8 = 1 << 2;
    /// `NvParagraphSpan::text_wrap`: standard greedy line wrapping (`text-wrap: wrap`).
    pub const NV_TEXT_WRAP_WRAP: u8 = 0;
    /// `NvParagraphSpan::text_wrap`: suppress soft line wrapping (`text-wrap: nowrap`).
    pub const NV_TEXT_WRAP_NOWRAP: u8 = 1;
    /// `NvParagraphSpan::text_wrap`: equalize line widths across heading/short blocks (`text-wrap: balance`).
    pub const NV_TEXT_WRAP_BALANCE: u8 = 2;
    /// `NvParagraphSpan::text_wrap`: optimize line breaks to avoid short orphan final lines (`text-wrap: pretty`).
    pub const NV_TEXT_WRAP_PRETTY: u8 = 3;
    /// `NvParagraphSpan::base_direction`: infer base direction from strong BiDi characters.
    pub const NV_BASE_DIR_AUTO: u8 = 0;
    /// `NvParagraphSpan::base_direction`: force left-to-right base direction.
    pub const NV_BASE_DIR_LTR: u8 = 1;
    /// `NvParagraphSpan::base_direction`: force right-to-left base direction.
    pub const NV_BASE_DIR_RTL: u8 = 2;
    /// `NvTextRun::line_height_unit`: absolute line height in points.
    pub const NV_LINE_HEIGHT_POINTS: u8 = 0;
    /// `NvTextRun::line_height_unit`: multiplier × 100 of `font_size`.
    pub const NV_LINE_HEIGHT_PERCENT: u8 = 1;
    /// `NvTextRun::line_height_unit`: `normal` (the font's own line height).
    pub const NV_LINE_HEIGHT_AUTO: u8 = 2;
}

/// Typed bitflags on one [`NvTextRun`] (`PLACEHOLDER`, `INTERACTIVE`, `NOWRAP`, `HIDDEN`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TextRunFlags(pub u8);

impl TextRunFlags {
    /// No run flags set (`0`).
    pub const EMPTY: Self = Self(0);
    /// Run is an inline embedded widget box placeholder ([`NV_TEXT_RUN_FLAG_PLACEHOLDER`]).
    pub const PLACEHOLDER: Self = Self(NV_TEXT_RUN_FLAG_PLACEHOLDER);
    /// Run participates in inline hit-testing/interaction ([`NV_TEXT_RUN_FLAG_INTERACTIVE`]).
    pub const INTERACTIVE: Self = Self(NV_TEXT_RUN_FLAG_INTERACTIVE);
    /// Run suppresses soft line wrapping ([`NV_TEXT_RUN_FLAG_NOWRAP`]).
    pub const NOWRAP: Self = Self(NV_TEXT_RUN_FLAG_NOWRAP);
    /// Run occupies layout space but is skipped during paint ([`NV_TEXT_RUN_FLAG_HIDDEN`]).
    pub const HIDDEN: Self = Self(NV_TEXT_RUN_FLAG_HIDDEN);

    /// Returns the raw `u8` bitmask.
    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    /// Returns `true` when every bit set in `other` is set in `self`.
    #[inline(always)]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns `true` when at least one bit in `other` is set in `self`.
    #[inline(always)]
    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }
}

impl BitOr for TextRunFlags {
    type Output = Self;

    #[inline(always)]
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for TextRunFlags {
    #[inline(always)]
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Element offset into `NvSceneView::paragraph_runs` (distinct from byte [`ArenaOffset`]).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParagraphRunIndex(pub u32);

impl ParagraphRunIndex {
    /// Starting element index `0`.
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` element index.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the element index as `usize`.
    #[inline(always)]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// Element count of [`NvTextRun`]s in a compiled paragraph (distinct from byte [`ByteLen`]).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParagraphRunCount(pub u32);

impl ParagraphRunCount {
    /// Zero runs (`0`).
    pub const ZERO: Self = Self(0);

    /// Returns the raw `u32` run count.
    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    /// Returns the run count as `usize`.
    #[inline(always)]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

const _: () = {
    assert!(size_of::<TextRunFlags>() == 1 && align_of::<TextRunFlags>() == align_of::<u8>());
    assert!(
        size_of::<ParagraphRunIndex>() == 4 && align_of::<ParagraphRunIndex>() == align_of::<u32>()
    );
    assert!(
        size_of::<ParagraphRunCount>() == 4 && align_of::<ParagraphRunCount>() == align_of::<u32>()
    );
};

/// One OpenType setting `(tag, value)` (8 bytes, `align = 4`, zero padding) in
/// [`NvTextParagraphView::font_settings`]: a variable-font axis coordinate or a feature value
/// (an exact integer: `0` off, `1` on, `n` alternate index).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 8)]
pub struct NvFontSetting {
    /// Big-endian 4-byte ASCII OpenType tag (e.g. `0x7767_6874` for `"wght"`).
    #[nativeview_abi(offset = 0)]
    pub tag: u32,
    /// Finite axis coordinate or integral feature value.
    #[nativeview_abi(offset = 4)]
    pub value: f32,
}

/// One styled UTF-8 text run inside a compiled paragraph (84 bytes, `align = 4`, zero pointers,
/// zero padding).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 84)]
pub struct NvTextRun {
    /// UTF-8 byte offset within paragraph text.
    #[nativeview_abi(offset = 0, c_type = "NvArenaOffset")]
    pub text_off: ArenaOffset,
    /// UTF-8 byte length (contiguous, monotonic, char-boundary aligned).
    #[nativeview_abi(offset = 4, c_type = "NvByteLen")]
    pub text_len: ByteLen,
    /// Owning leaf `NodeId` (or paragraph root for single-run paragraphs).
    #[nativeview_abi(offset = 8, c_type = "NvNodeId")]
    pub node_id: NodeId,
    /// Resolved RGBA8888 text color (including active `:hover`/`:active` state rules).
    #[nativeview_abi(offset = 12)]
    pub color: u32,
    /// Inline highlight RGBA8888 background (`0` = transparent, e.g. `<code>`).
    #[nativeview_abi(offset = 16)]
    pub background: u32,
    /// Sanitized logical points (finite, `> 0`).
    #[nativeview_abi(offset = 20)]
    pub font_size: f32,
    /// Sanitized logical points (finite).
    #[nativeview_abi(offset = 24)]
    pub letter_spacing: f32,
    /// Value per `line_height_unit` (finite).
    #[nativeview_abi(offset = 28)]
    pub line_height: f32,
    /// Byte offset into `text_slab` / `font_families_slab`.
    #[nativeview_abi(offset = 32, c_type = "NvArenaOffset")]
    pub font_family_off: ArenaOffset,
    /// Byte length (`0` = host default UI font).
    #[nativeview_abi(offset = 36, c_type = "NvByteLen")]
    pub font_family_len: ByteLen,
    /// CSS weight clamped `100..=900`.
    #[nativeview_abi(offset = 40)]
    pub font_weight: u16,
    /// `NV_LINE_HEIGHT_{POINTS,PERCENT,AUTO}`.
    #[nativeview_abi(offset = 42)]
    pub line_height_unit: u8,
    /// `NV_FONT_STYLE_*`.
    #[nativeview_abi(offset = 43)]
    pub font_style: u8,
    /// `NV_TEXT_DECORATION_*` bitflags.
    #[nativeview_abi(offset = 44)]
    pub text_decoration: u8,
    /// `NV_TEXT_RUN_FLAG_*` bitflags.
    #[nativeview_abi(offset = 45, c_type = "u8")]
    pub run_flags: TextRunFlags,
    /// `NV_TEXT_DECORATION_STYLE_*` (`0` = Solid, `1` = Double, `2` = Dotted, `3` = Dashed, `4` = Wavy).
    #[nativeview_abi(offset = 46)]
    pub text_decoration_style: u8,
    /// `NV_TEXT_DECORATION_SET_*` bitflags: which of `text_decoration_color`,
    /// `text_decoration_thickness` and `text_underline_offset` hold a value (the others are `auto`).
    #[nativeview_abi(offset = 47)]
    pub text_decoration_set: u8,
    /// Resolved inherited `nv.res.font_variations` `ResourceId` (`0` = normal/none).
    #[nativeview_abi(offset = 48)]
    pub font_variations: u32,
    /// Start index of the run's axes in [`NvTextParagraphView::font_settings`].
    #[nativeview_abi(offset = 52)]
    pub font_var_off: u16,
    /// Number of the run's axes in [`NvTextParagraphView::font_settings`].
    #[nativeview_abi(offset = 54)]
    pub font_var_len: u16,
    /// Resolved inherited `nv.res.font_features` `ResourceId` (`0` = normal/none).
    #[nativeview_abi(offset = 56)]
    pub font_features: u32,
    /// Start index of the run's features in [`NvTextParagraphView::font_settings`].
    #[nativeview_abi(offset = 60)]
    pub font_feat_off: u16,
    /// Number of the run's features in [`NvTextParagraphView::font_settings`].
    #[nativeview_abi(offset = 62)]
    pub font_feat_len: u16,
    /// Baseline shift in logical points, positive raises (`vertical-align: super | sub`, resolved
    /// in core so every host paints and measures the same offset). Paint-only: the line box keeps
    /// its unshifted metrics.
    #[nativeview_abi(offset = 64)]
    pub baseline_shift: f32,
    /// Resolved inherited `nv.res.text` `ResourceId` for `Typography::font_family` (`0` = host default).
    #[nativeview_abi(offset = 68)]
    pub font_family: u32,
    /// RGBA8888 color of the decoration lines when `NV_TEXT_DECORATION_SET_COLOR` is set; without
    /// it they have `color`.
    #[nativeview_abi(offset = 72)]
    pub text_decoration_color: u32,
    /// Thickness of every decoration line in logical points (finite, `>= 0`; hosts paint at least
    /// one device pixel) when `NV_TEXT_DECORATION_SET_THICKNESS` is set; without it the host's own.
    #[nativeview_abi(offset = 76)]
    pub text_decoration_thickness: f32,
    /// Distance in logical points from the baseline down to the top edge of the underline (finite,
    /// negative raises) when `NV_TEXT_DECORATION_SET_OFFSET` is set; without it the host's own.
    #[nativeview_abi(offset = 80)]
    pub text_underline_offset: f32,
}

impl NvTextRun {
    /// The color of the decoration lines: their own, else that of the text.
    #[inline]
    pub const fn decoration_color(&self) -> u32 {
        if self.text_decoration_set & NV_TEXT_DECORATION_SET_COLOR != 0 {
            self.text_decoration_color
        } else {
            self.color
        }
    }

    /// The thickness of the decoration lines in logical points, `None` for the host's own.
    #[inline]
    pub const fn decoration_thickness(&self) -> Option<f32> {
        if self.text_decoration_set & NV_TEXT_DECORATION_SET_THICKNESS != 0 {
            Some(self.text_decoration_thickness)
        } else {
            None
        }
    }

    /// The distance from the baseline down to the top edge of the underline in logical points,
    /// `None` for the host's own.
    #[inline]
    pub const fn underline_offset(&self) -> Option<f32> {
        if self.text_decoration_set & NV_TEXT_DECORATION_SET_OFFSET != 0 {
            Some(self.text_underline_offset)
        } else {
            None
        }
    }
}

/// Compact published descriptor for one compiled paragraph root (40 bytes, `align = 4`, zero
/// pointers, zero padding).
///
/// `text_{off,len}` and `run_{off,len}` describe what the paragraph paints; while a
/// `text-overflow` cut is applied that is the truncated text with its mark. `full_text_{off,len}`
/// always address the paragraph's logical text (what assistive technology reads and what layout
/// measures), in the same slab as `text_off`. Both ranges are equal when nothing is cut.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NvAbi)]
#[nativeview_abi(size = 40)]
pub struct NvParagraphSpan {
    /// Paragraph root `NodeId` (enables O(1) swap-remove).
    #[nativeview_abi(offset = 0, c_type = "NvNodeId")]
    pub owner_node_id: NodeId,
    /// Byte offset of the painted text in `paragraph_text` (or `text_slab` when
    /// `NV_PARAGRAPH_FLAG_STORE_TEXT_SLAB`).
    #[nativeview_abi(offset = 4, c_type = "NvArenaOffset")]
    pub text_off: ArenaOffset,
    /// Painted concatenated UTF-8 byte length.
    #[nativeview_abi(offset = 8, c_type = "NvByteLen")]
    pub text_len: ByteLen,
    /// Element offset in `paragraph_runs`.
    #[nativeview_abi(offset = 12, c_type = "u32")]
    pub run_off: ParagraphRunIndex,
    /// Element count in `paragraph_runs`.
    #[nativeview_abi(offset = 16, c_type = "u32")]
    pub run_len: ParagraphRunCount,
    /// Maximum painted lines (`0` = unlimited).
    #[nativeview_abi(offset = 20)]
    pub max_lines: u32,
    /// `NV_TEXT_ALIGN_*`.
    #[nativeview_abi(offset = 24)]
    pub text_align: u8,
    /// `NV_WHITE_SPACE_*`.
    #[nativeview_abi(offset = 25)]
    pub white_space: u8,
    /// `NV_WORD_BREAK_*`.
    #[nativeview_abi(offset = 26)]
    pub word_break: u8,
    /// `NV_OVERFLOW_WRAP_*`.
    #[nativeview_abi(offset = 27)]
    pub overflow_wrap: u8,
    /// `NV_BASE_DIR_{AUTO,LTR,RTL}`.
    #[nativeview_abi(offset = 28)]
    pub base_direction: u8,
    /// `NV_PARAGRAPH_FLAG_*` bitflags.
    #[nativeview_abi(offset = 29)]
    pub flags: u8,
    /// `NV_TEXT_WRAP_{WRAP,NOWRAP,BALANCE,PRETTY}`.
    #[nativeview_abi(offset = 30)]
    pub text_wrap: u8,
    /// Must be `0`.
    #[nativeview_abi(offset = 31)]
    pub _reserved: u8,
    /// Byte offset of the logical (never truncated) text, in the same slab as `text_off`.
    #[nativeview_abi(offset = 32, c_type = "NvArenaOffset")]
    pub full_text_off: ArenaOffset,
    /// Logical (never truncated) UTF-8 byte length.
    #[nativeview_abi(offset = 36, c_type = "NvByteLen")]
    pub full_text_len: ByteLen,
}

impl NvParagraphSpan {
    /// Sets the painted text range and the logical text range to `off..off + len` (no cut).
    #[inline]
    pub fn set_text(&mut self, off: ArenaOffset, len: ByteLen) {
        self.text_off = off;
        self.text_len = len;
        self.full_text_off = off;
        self.full_text_len = len;
    }

    /// `true` while the painted text differs from the logical text (a `text-overflow` cut).
    #[inline]
    pub const fn is_truncated(&self) -> bool {
        self.text_off.raw() != self.full_text_off.raw() || self.text_len.raw() != self.full_text_len.raw()
    }
}

/// Borrowed paragraph view handed to `NvRuntimeMeasureParagraphFn` /
/// `NvRuntimeHitTestParagraphFn` (72 B on 64-bit, 48 B on 32-bit, zero padding).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
pub struct NvTextParagraphView {
    /// Maximum painted lines (`0` = unlimited).
    #[nativeview_abi(offset = 0)]
    pub max_lines: u32,
    /// Number of [`NvTextRun`] entries in `runs`.
    #[nativeview_abi(offset = 4)]
    pub run_count: u32,
    /// `NV_TEXT_ALIGN_*`.
    #[nativeview_abi(offset = 8)]
    pub text_align: u8,
    /// `NV_WHITE_SPACE_*`.
    #[nativeview_abi(offset = 9)]
    pub white_space: u8,
    /// `NV_WORD_BREAK_*`.
    #[nativeview_abi(offset = 10)]
    pub word_break: u8,
    /// `NV_OVERFLOW_WRAP_*`.
    #[nativeview_abi(offset = 11)]
    pub overflow_wrap: u8,
    /// `NV_BASE_DIR_{AUTO,LTR,RTL}`.
    #[nativeview_abi(offset = 12)]
    pub base_direction: u8,
    /// `NV_PARAGRAPH_FLAG_*` bitflags.
    #[nativeview_abi(offset = 13)]
    pub flags: u8,
    /// `NV_TEXT_WRAP_{WRAP,NOWRAP,BALANCE,PRETTY}`.
    #[nativeview_abi(offset = 14)]
    pub text_wrap: u8,
    /// Must be `0`.
    #[nativeview_abi(offset = 15)]
    pub _reserved: u8,
    /// Always resolved contiguous UTF-8 paragraph text.
    pub text: NvStrSlice,
    /// Borrowed `store.text_slab()` for `run.font_family_{off,len}`.
    pub font_families_slab: NvStrSlice,
    /// Borrowed slice of `run_count` [`NvTextRun`] entries.
    pub runs: *const NvTextRun,
    /// Borrowed flat slice of `font_setting_count` [`NvFontSetting`] entries referenced by
    /// `NvTextRun::font_{var,feat}_{off,len}` (null when `font_setting_count == 0`).
    pub font_settings: *const NvFontSetting,
    /// Element count of `font_settings`.
    pub font_setting_count: u32,
    /// Must be `0`.
    pub _pad: u32,
}

/// Paragraph-content-local placement of one inline embedded widget placeholder
/// (`WidgetSpan` / `Display::InlineBlock` / `Display::InlineFlex`) returned by
/// [`super::NvRuntimeLayoutParagraphPlaceholdersFn`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NvAbi)]
#[nativeview_abi(size = 20)]
pub struct NvPlaceholderLayout {
    /// Widget box `NodeId` owning this placeholder run.
    #[nativeview_abi(offset = 0)]
    pub node_id: NodeId,
    /// Horizontal offset relative to the paragraph's content-box left edge in logical points.
    #[nativeview_abi(offset = 4)]
    pub x: f32,
    /// Vertical offset relative to the paragraph's content-box top edge in logical points.
    #[nativeview_abi(offset = 8)]
    pub y: f32,
    /// Outer margin-box width reserved for the widget in logical points.
    #[nativeview_abi(offset = 12)]
    pub width: f32,
    /// Outer margin-box height reserved for the widget in logical points.
    #[nativeview_abi(offset = 16)]
    pub height: f32,
}

const _: () = {
    use core::mem::{align_of, offset_of, size_of};
    use super::{NV_FONT_SETTING_SIZE, NV_PARAGRAPH_SPAN_SIZE, NV_TEXT_RUN_SIZE};

    assert!(size_of::<NvPlaceholderLayout>() == 20);
    assert!(align_of::<NvPlaceholderLayout>() == 4);
    assert!(offset_of!(NvPlaceholderLayout, node_id) == 0);
    assert!(offset_of!(NvPlaceholderLayout, x) == 4);
    assert!(offset_of!(NvPlaceholderLayout, y) == 8);
    assert!(offset_of!(NvPlaceholderLayout, width) == 12);
    assert!(offset_of!(NvPlaceholderLayout, height) == 16);
    assert!(size_of::<NvFontSetting>() == NV_FONT_SETTING_SIZE);
    assert!(align_of::<NvFontSetting>() == 4);
    assert!(size_of::<NvTextRun>() == NV_TEXT_RUN_SIZE);
    assert!(align_of::<NvTextRun>() == 4);
    assert!(size_of::<NvParagraphSpan>() == NV_PARAGRAPH_SPAN_SIZE);
    assert!(align_of::<NvParagraphSpan>() == 4);
    assert!(offset_of!(NvTextParagraphView, text) == 16);
    assert!(offset_of!(NvTextParagraphView, font_families_slab) == 16 + size_of::<NvStrSlice>());
    assert!(offset_of!(NvTextParagraphView, runs) == 16 + 2 * size_of::<NvStrSlice>());
    assert!(
        offset_of!(NvTextParagraphView, font_settings)
            == 16 + 2 * size_of::<NvStrSlice>() + size_of::<*const NvTextRun>()
    );
    assert!(
        size_of::<NvTextParagraphView>()
            == 16
                + 2 * size_of::<NvStrSlice>()
                + size_of::<*const NvTextRun>()
                + size_of::<*const NvFontSetting>()
                + 8
    );
};
