//! Flat `SelectOptions` resource (`nv.res.select_options`), [`SelectEvent`] ABI, and zero-alloc
//! index payload helpers for [`crate::Select`].

use nativeview_abi::{EventEnum, Key64, NvAbi};
use nativeview_store::{
    OptionItem, OptionList, OptionListIter, OptionListKind, OptionListView, OptionRef,
    OPTION_FLAG_DISABLED,
};

/// Maximum number of options permitted in a single [`SelectOptions`] resource.
pub const MAX_SELECT_OPTIONS: usize = 2048;

/// Maximum UTF-8 byte length permitted for any option `value` or `label`.
pub const MAX_SELECT_STR_BYTES: usize = 1024;

/// Option flags bit 0: option is disabled and cannot be selected.
pub const SELECT_OPTION_FLAG_DISABLED: u32 = OPTION_FLAG_DISABLED;

/// Sentinel `u32` payload indicating no option is selected (`None`).
pub const SELECT_NONE: u32 = u32::MAX;

nativeview_store::word_newtype! {
    /// Zero-based selected option index on [`crate::Select`] (`< 0` = unselected / placeholder).
    pub struct SelectIndex(pub i32);
}

impl SelectIndex {
    /// Sentinel value indicating no option is selected (`-1`).
    pub const NONE: Self = Self(-1);

    /// Returns the raw signed option index (`< 0` = unselected).
    #[inline(always)]
    #[must_use]
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Returns the raw signed option index (`< 0` = unselected).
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

    /// Returns the zero-based option index as `Option<usize>`, or `None` when unselected (`< 0`).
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

/// Events emitted by the [`crate::Select`] table (`nv.select`).
///
/// Inline payload word `payload[0]` carries the zero-based selected option index encoded via
/// [`encode_select_index`] (`SELECT_NONE` = `u32::MAX` when unselected).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvSelectEvent", c_prefix = "NV_SELECT_EVENT_")]
pub enum SelectEvent {
    /// User selected an option (or cleared selection to `SELECT_NONE`).
    Change = 0,
}

/// Encodes an optional zero-based option index into an inline event payload word (`SELECT_NONE`
/// for `None` or indices `>= u32::MAX as usize`).
#[inline]
pub const fn encode_select_index(index: Option<usize>) -> u32 {
    match index {
        Some(i) if i < SELECT_NONE as usize => i as u32,
        _ => SELECT_NONE,
    }
}

/// Decodes an inline event payload word back into an optional zero-based option index (`None` for
/// [`SELECT_NONE`]).
#[inline]
pub const fn decode_select_index(word: u32) -> Option<usize> {
    if word == SELECT_NONE {
        None
    } else {
        Some(word as usize)
    }
}

/// Owned select option entry stored inside [`SelectOptions`].
pub type SelectOptionItem = OptionItem;

/// Zero-copy borrowed reference to a single option inside [`SelectOptionsView`].
pub type SelectOptionRef<'a> = OptionRef<'a>;

/// Flat-word resource holding the ordered option list for a [`crate::Select`] node
/// (`nv.res.select_options`).
///
/// ## Deterministic Little-Endian Word Layout
///
/// - `word[0] = count` (`<= MAX_SELECT_OPTIONS = 2048`)
/// - For each option `0..count`:
///   - `flags: u32` (`bit 0 = disabled`; all upper bits must be `0`)
///   - `value_len: u32` (`<= MAX_SELECT_STR_BYTES = 1024`), followed by `value_len.div_ceil(4)` LE
///     UTF-8 words with zeroed trailing padding bytes
///   - `label_len: u32` (`<= MAX_SELECT_STR_BYTES = 1024`), followed by `label_len.div_ceil(4)` LE
///     UTF-8 words with zeroed trailing padding bytes
pub type SelectOptions = OptionList<SelectOptionsKind>;

/// [`OptionListKind`] of [`SelectOptions`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SelectOptionsKind;

impl OptionListKind for SelectOptionsKind {
    const KIND: Key64 = Key64::of("nv.res.select_options");
    const MAX_ITEMS: usize = MAX_SELECT_OPTIONS;
    const MAX_STR_BYTES: usize = MAX_SELECT_STR_BYTES;
}

/// Zero-copy, zero-allocation borrowed view over a validated [`SelectOptions`] word buffer.
pub type SelectOptionsView<'a> = OptionListView<'a>;

/// Zero-allocation iterator over a validated [`SelectOptionsView`].
pub type SelectOptionsIter<'a> = OptionListIter<'a>;
