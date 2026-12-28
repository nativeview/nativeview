//! Flat [`SegmentedOptions`] resource (`nv.res.segmented_options`), [`SegmentedControlEvent`] ABI,
//! and zero-allocation index and navigation helpers for [`crate::SegmentedControl`].

use nativeview_abi::{EventEnum, Key64, NvAbi};
use nativeview_store::{
    OptionItem, OptionList, OptionListIter, OptionListKind, OptionListView, OptionRef,
    OPTION_FLAG_DISABLED,
};

/// Maximum number of segments permitted in a single [`SegmentedOptions`] resource.
pub const MAX_SEGMENTS: usize = 32;

/// Maximum UTF-8 byte length permitted for any segment `value` or `label`.
pub const MAX_SEGMENT_STR_BYTES: usize = 1024;

/// Segment option flags bit 0: segment is disabled and cannot be selected.
pub const SEGMENT_OPTION_FLAG_DISABLED: u32 = OPTION_FLAG_DISABLED;

/// Sentinel `u32` payload indicating no segment is selected (`None`).
pub const SEGMENT_NONE: u32 = u32::MAX;

nativeview_store::word_newtype! {
    /// Zero-based selected segment index on [`crate::SegmentedControl`] (`< 0` = none selected).
    pub struct SegmentIndex(pub i32);
}

impl SegmentIndex {
    /// Sentinel value indicating no segment is selected (`-1`).
    pub const NONE: Self = Self(-1);

    /// Returns the raw signed segment index (`< 0` = none selected).
    #[inline(always)]
    #[must_use]
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Returns the raw signed segment index (`< 0` = none selected).
    #[inline(always)]
    #[must_use]
    pub const fn get(self) -> i32 {
        self.0
    }

    /// Encodes the signed index into its wire `u32` word representation.
    #[inline(always)]
    #[must_use]
    pub const fn to_word(self) -> u32 {
        self.0 as u32
    }

    /// Returns the zero-based segment index as `Option<usize>`, or `None` when unselected (`< 0`).
    #[inline(always)]
    #[must_use]
    pub const fn as_usize(self) -> Option<usize> {
        if self.0 < 0 {
            None
        } else {
            Some(self.0 as usize)
        }
    }
}

/// Events emitted by the [`crate::SegmentedControl`] table (`nv.segmented_control`).
///
/// Inline payload word `payload[0]` carries the zero-based selected segment index encoded via
/// [`encode_segment_index`] (`SEGMENT_NONE` = `u32::MAX` when unselected).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(
    name = "NvSegmentedControlEvent",
    c_prefix = "NV_SEGMENTED_CONTROL_EVENT_"
)]
pub enum SegmentedControlEvent {
    /// User selected a segment (or cleared selection to `SEGMENT_NONE`).
    Change = 0,
}

/// Encodes an optional zero-based segment index into an inline event payload word (`SEGMENT_NONE`
/// for `None` or indices `>= u32::MAX as usize`).
#[inline]
pub const fn encode_segment_index(index: Option<usize>) -> u32 {
    match index {
        Some(i) if i < SEGMENT_NONE as usize => i as u32,
        _ => SEGMENT_NONE,
    }
}

/// Decodes an inline event payload word back into an optional zero-based segment index (`None` for
/// [`SEGMENT_NONE`]).
#[inline]
pub const fn decode_segment_index(word: u32) -> Option<usize> {
    if word == SEGMENT_NONE {
        None
    } else {
        Some(word as usize)
    }
}

/// Maps a target-local normalized horizontal coordinate `norm_x` in `[0.0, 1.0]` to a zero-based
/// segment index for a control with `count` equal-width segments (mirrored when `is_rtl` is true).
///
/// Returns `None` when `count == 0` or `norm_x` is non-finite.
#[inline]
pub fn segment_index_from_norm(norm_x: f32, count: usize, is_rtl: bool) -> Option<usize> {
    if count == 0 || !norm_x.is_finite() {
        return None;
    }
    let clamped = norm_x.clamp(0.0, 1.0);
    let logical = if is_rtl { 1.0 - clamped } else { clamped };
    let idx = (logical * (count as f32)).floor() as usize;
    Some(idx.min(count - 1))
}

/// Owned segment option entry stored inside [`SegmentedOptions`].
pub type SegmentOptionItem = OptionItem;

/// Zero-copy borrowed reference to a single segment inside [`SegmentedOptionsView`].
pub type SegmentOptionRef<'a> = OptionRef<'a>;

/// Flat-word resource holding the ordered segment list for a [`crate::SegmentedControl`] node
/// (`nv.res.segmented_options`).
///
/// ## Deterministic Little-Endian Word Layout
///
/// - `word[0] = count` (`<= MAX_SEGMENTS = 32`)
/// - For each segment `0..count`:
///   - `flags: u32` (`bit 0 = disabled`; all upper bits must be `0`)
///   - `value_len: u32` (`<= MAX_SEGMENT_STR_BYTES = 1024`), followed by `value_len.div_ceil(4)` LE
///     UTF-8 words with zeroed trailing padding bytes
///   - `label_len: u32` (`<= MAX_SEGMENT_STR_BYTES = 1024`), followed by `label_len.div_ceil(4)` LE
///     UTF-8 words with zeroed trailing padding bytes
pub type SegmentedOptions = OptionList<SegmentedOptionsKind>;

/// [`OptionListKind`] of [`SegmentedOptions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SegmentedOptionsKind;

impl OptionListKind for SegmentedOptionsKind {
    const KIND: Key64 = Key64::of("nv.res.segmented_options");
    const MAX_ITEMS: usize = MAX_SEGMENTS;
    const MAX_STR_BYTES: usize = MAX_SEGMENT_STR_BYTES;
}

/// Zero-copy, zero-allocation borrowed view over a validated [`SegmentedOptions`] word buffer.
pub type SegmentedOptionsView<'a> = OptionListView<'a>;

/// Zero-allocation iterator over a validated [`SegmentedOptionsView`].
pub type SegmentedOptionsIter<'a> = OptionListIter<'a>;

/// Resolves RTL-aware keyboard navigation (`ArrowLeft`, `ArrowRight`, `Home`, `End`) over `count`
/// segments (`<= 32`) using `disabled_mask`, skipping disabled segments.
///
/// Arrow keys wrap around the radiogroup per WAI-ARIA APG; `Home`/`End` jump to the first/last
/// enabled segment. Returns `None` for unhandled keys or when all segments are disabled.
#[inline]
pub fn resolve_segment_nav_key(
    key: &str,
    current: Option<usize>,
    disabled_mask: u32,
    count: usize,
    is_rtl: bool,
) -> Option<usize> {
    let n = count.min(MAX_SEGMENTS);
    if n == 0 {
        return None;
    }
    let is_enabled = |i: usize| i < n && (disabled_mask & (1u32 << i)) == 0;
    let first_enabled = || (0..n).find(|&i| is_enabled(i));
    let last_enabled = || (0..n).rev().find(|&i| is_enabled(i));

    match key {
        "Home" => first_enabled(),
        "End" => last_enabled(),
        "ArrowRight" | "ArrowLeft" => {
            let forward = (key == "ArrowRight") ^ is_rtl;
            let start = match current {
                Some(i) if i < n => i,
                _ => return if forward { first_enabled() } else { last_enabled() },
            };
            for step in 1..=n {
                let candidate = if forward {
                    (start + step) % n
                } else {
                    (start + n - (step % n)) % n
                };
                if is_enabled(candidate) {
                    return Some(candidate);
                }
            }
            None
        }
        _ => None,
    }
}
