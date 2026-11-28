//! Multi-run inline attributed paragraph ABI records (`NveTextRun`, `NveParagraphSpan`,
//! `NveTextParagraphView`) published zero-copy on [`super::NveSceneView`] and passed to
//! [`super::NveRuntimeMeasureParagraphFn`] / [`super::NveRuntimeHitTestParagraphFn`].

use core::mem::{align_of, size_of};
use core::ops::{BitOr, BitOrAssign};

use nve_abi_macros::NveAbi;

use crate::id::{ArenaOffset, ByteLen, NodeId};
use crate::value::NveStrSlice;

use super::{
    NVE_TEXT_RUN_FLAG_HIDDEN, NVE_TEXT_RUN_FLAG_INTERACTIVE, NVE_TEXT_RUN_FLAG_LINK,
    NVE_TEXT_RUN_FLAG_NOWRAP,
};

/// Typed bitflags on one [`NveTextRun`] (`LINK`, `INTERACTIVE`, `NOWRAP`, `HIDDEN`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TextRunFlags(pub u8);

impl TextRunFlags {
    pub const EMPTY: Self = Self(0);
    pub const LINK: Self = Self(NVE_TEXT_RUN_FLAG_LINK);
    pub const INTERACTIVE: Self = Self(NVE_TEXT_RUN_FLAG_INTERACTIVE);
    pub const NOWRAP: Self = Self(NVE_TEXT_RUN_FLAG_NOWRAP);
    pub const HIDDEN: Self = Self(NVE_TEXT_RUN_FLAG_HIDDEN);

    #[inline(always)]
    pub const fn raw(self) -> u8 {
        self.0
    }

    #[inline(always)]
    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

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

/// Element offset into `NveSceneView::paragraph_runs` (distinct from byte [`ArenaOffset`]).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParagraphRunIndex(pub u32);

impl ParagraphRunIndex {
    pub const ZERO: Self = Self(0);

    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

    #[inline(always)]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

/// Element count of [`NveTextRun`]s in a compiled paragraph (distinct from byte [`ByteLen`]).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ParagraphRunCount(pub u32);

impl ParagraphRunCount {
    pub const ZERO: Self = Self(0);

    #[inline(always)]
    pub const fn raw(self) -> u32 {
        self.0
    }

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

/// One styled UTF-8 text run inside a compiled paragraph (48 bytes, `align = 4`, zero pointers,
/// zero padding).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, NveAbi)]
#[nve_abi(size = 48)]
pub struct NveTextRun {
    /// UTF-8 byte offset within paragraph text.
    #[nve_abi(offset = 0, c_type = "NveArenaOffset")]
    pub text_off: ArenaOffset,
    /// UTF-8 byte length (contiguous, monotonic, char-boundary aligned).
    #[nve_abi(offset = 4, c_type = "NveByteLen")]
    pub text_len: ByteLen,
    /// Owning leaf `NodeId` (or paragraph root for single-run paragraphs).
    #[nve_abi(offset = 8, c_type = "NveNodeId")]
    pub node_id: NodeId,
    /// Resolved RGBA8888 text color (including active `:hover`/`:active` state rules).
    #[nve_abi(offset = 12)]
    pub color: u32,
    /// Inline highlight RGBA8888 background (`0` = transparent, e.g. `<code>`).
    #[nve_abi(offset = 16)]
    pub background: u32,
    /// Sanitized logical points (finite, `> 0`).
    #[nve_abi(offset = 20)]
    pub font_size: f32,
    /// Sanitized logical points (finite).
    #[nve_abi(offset = 24)]
    pub letter_spacing: f32,
    /// Value per `line_height_unit` (finite).
    #[nve_abi(offset = 28)]
    pub line_height: f32,
    /// Byte offset into `text_slab` / `font_families_slab`.
    #[nve_abi(offset = 32, c_type = "NveArenaOffset")]
    pub font_family_off: ArenaOffset,
    /// Byte length (`0` = host default UI font).
    #[nve_abi(offset = 36, c_type = "NveByteLen")]
    pub font_family_len: ByteLen,
    /// CSS weight clamped `100..=900`.
    #[nve_abi(offset = 40)]
    pub font_weight: u16,
    /// `NVE_LINE_HEIGHT_{POINTS,PERCENT,AUTO}`.
    #[nve_abi(offset = 42)]
    pub line_height_unit: u8,
    /// `NVE_FONT_STYLE_*`.
    #[nve_abi(offset = 43)]
    pub font_style: u8,
    /// `NVE_TEXT_DECORATION_*` bitflags.
    #[nve_abi(offset = 44)]
    pub text_decoration: u8,
    /// `NVE_VERTICAL_ALIGN_*`.
    #[nve_abi(offset = 45)]
    pub vertical_align: u8,
    /// `NVE_TEXT_RUN_FLAG_*` bitflags.
    #[nve_abi(offset = 46, c_type = "u8")]
    pub run_flags: TextRunFlags,
    /// Must be `0`.
    #[nve_abi(offset = 47)]
    pub _reserved: u8,
}

/// Compact published descriptor for one compiled paragraph root (32 bytes, `align = 4`, zero
/// pointers, zero padding).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, NveAbi)]
#[nve_abi(size = 32)]
pub struct NveParagraphSpan {
    /// Paragraph root `NodeId` (enables O(1) swap-remove).
    #[nve_abi(offset = 0, c_type = "NveNodeId")]
    pub owner_node_id: NodeId,
    /// Byte offset in `paragraph_text` (or `text_slab` when `NVE_PARAGRAPH_FLAG_STORE_TEXT_SLAB`).
    #[nve_abi(offset = 4, c_type = "NveArenaOffset")]
    pub text_off: ArenaOffset,
    /// Total concatenated UTF-8 byte length.
    #[nve_abi(offset = 8, c_type = "NveByteLen")]
    pub text_len: ByteLen,
    /// Element offset in `paragraph_runs`.
    #[nve_abi(offset = 12, c_type = "u32")]
    pub run_off: ParagraphRunIndex,
    /// Element count in `paragraph_runs`.
    #[nve_abi(offset = 16, c_type = "u32")]
    pub run_len: ParagraphRunCount,
    /// Maximum painted lines (`0` = unlimited).
    #[nve_abi(offset = 20)]
    pub max_lines: u32,
    /// `NVE_TEXT_ALIGN_*`.
    #[nve_abi(offset = 24)]
    pub text_align: u8,
    /// `NVE_WHITE_SPACE_*`.
    #[nve_abi(offset = 25)]
    pub white_space: u8,
    /// `NVE_WORD_BREAK_*`.
    #[nve_abi(offset = 26)]
    pub word_break: u8,
    /// `NVE_OVERFLOW_WRAP_*`.
    #[nve_abi(offset = 27)]
    pub overflow_wrap: u8,
    /// `NVE_BASE_DIR_{AUTO,LTR,RTL}`.
    #[nve_abi(offset = 28)]
    pub base_direction: u8,
    /// `NVE_PARAGRAPH_FLAG_*` bitflags.
    #[nve_abi(offset = 29)]
    pub flags: u8,
    /// Must be `0`.
    #[nve_abi(offset = 30)]
    pub _reserved: u16,
}

/// Borrowed paragraph view handed to `NveRuntimeMeasureParagraphFn` /
/// `NveRuntimeHitTestParagraphFn` (56 B on 64-bit, 36 B on 32-bit, zero padding).
#[repr(C)]
#[derive(Debug, Clone, Copy, NveAbi)]
pub struct NveTextParagraphView {
    /// Maximum painted lines (`0` = unlimited).
    #[nve_abi(offset = 0)]
    pub max_lines: u32,
    /// Number of [`NveTextRun`] entries in `runs`.
    #[nve_abi(offset = 4)]
    pub run_count: u32,
    /// `NVE_TEXT_ALIGN_*`.
    #[nve_abi(offset = 8)]
    pub text_align: u8,
    /// `NVE_WHITE_SPACE_*`.
    #[nve_abi(offset = 9)]
    pub white_space: u8,
    /// `NVE_WORD_BREAK_*`.
    #[nve_abi(offset = 10)]
    pub word_break: u8,
    /// `NVE_OVERFLOW_WRAP_*`.
    #[nve_abi(offset = 11)]
    pub overflow_wrap: u8,
    /// `NVE_BASE_DIR_{AUTO,LTR,RTL}`.
    #[nve_abi(offset = 12)]
    pub base_direction: u8,
    /// `NVE_PARAGRAPH_FLAG_*` bitflags.
    #[nve_abi(offset = 13)]
    pub flags: u8,
    /// Must be `0`.
    #[nve_abi(offset = 14)]
    pub _reserved: u16,
    /// Always resolved contiguous UTF-8 paragraph text.
    pub text: NveStrSlice,
    /// Borrowed `store.text_slab()` for `run.font_family_{off,len}`.
    pub font_families_slab: NveStrSlice,
    /// Borrowed slice of `run_count` [`NveTextRun`] entries.
    pub runs: *const NveTextRun,
}
