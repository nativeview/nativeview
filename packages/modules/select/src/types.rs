//! Flat `SelectOptions` resource (`nv.res.select_options`), [`SelectEvent`] ABI, and zero-alloc
//! index payload helpers for [`crate::Select`].

use nativeview_abi::{EventEnum, Key64, NvAbi};
use nativeview_store::{
    FlatResource, ValidatedWords, padded_word_len, read_str_words_unchecked, validate_str_words,
    write_str_words,
};

/// Maximum number of options permitted in a single [`SelectOptions`] resource.
pub const MAX_SELECT_OPTIONS: usize = 2048;

/// Maximum UTF-8 byte length permitted for any option `value` or `label`.
pub const MAX_SELECT_STR_BYTES: usize = 1024;

/// Option flags bit 0: option is disabled and cannot be selected.
pub const SELECT_OPTION_FLAG_DISABLED: u32 = 1 << 0;

/// Sentinel `u32` payload indicating no option is selected (`None`).
pub const SELECT_NONE: u32 = u32::MAX;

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
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SelectOptionItem {
    /// Machine-readable option value reported on selection.
    pub value: String,
    /// Human-readable option label displayed to the user.
    pub label: String,
    /// Whether this option is disabled.
    pub disabled: bool,
}

impl SelectOptionItem {
    /// Creates an enabled option with `value` and display `label`.
    #[inline]
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }

    /// Sets whether this option is disabled.
    #[inline]
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Zero-copy borrowed reference to a single option inside [`SelectOptionsView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SelectOptionRef<'a> {
    /// Machine-readable option value.
    pub value: &'a str,
    /// Human-readable option label.
    pub label: &'a str,
    /// Whether this option is disabled.
    pub disabled: bool,
}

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
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct SelectOptions(pub Vec<SelectOptionItem>);

impl SelectOptions {
    /// Creates a new [`SelectOptions`] resource from `items`.
    #[inline]
    #[must_use]
    pub fn new(items: Vec<SelectOptionItem>) -> Self {
        Self(items)
    }

    /// Every option label, one per line ([`nativeview_store::lines::join_lines`]): the
    /// `Select::sizing_labels` row field a trigger is sized to fit.
    #[must_use]
    pub fn sizing_labels(&self) -> String {
        nativeview_store::lines::join_lines(self.0.iter().map(|o| o.label.as_str()))
    }

    /// Returns the underlying option slice.
    #[inline]
    pub fn items(&self) -> &[SelectOptionItem] {
        &self.0
    }

    /// Number of options in the list.
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` when there are no options.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<Vec<SelectOptionItem>> for SelectOptions {
    #[inline]
    fn from(items: Vec<SelectOptionItem>) -> Self {
        Self(items)
    }
}

impl FromIterator<SelectOptionItem> for SelectOptions {
    fn from_iter<T: IntoIterator<Item = SelectOptionItem>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}

/// Zero-copy, zero-allocation borrowed view over a validated [`SelectOptions`] word buffer.
#[derive(Debug, Clone, Copy)]
pub struct SelectOptionsView<'a> {
    words: &'a [u32],
}

impl<'a> SelectOptionsView<'a> {
    /// Number of options encoded in this resource.
    #[inline]
    pub fn len(&self) -> usize {
        self.words.first().copied().unwrap_or(0) as usize
    }

    /// Returns `true` when this resource contains zero options.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Underlying validated `u32` word buffer.
    #[inline]
    pub fn as_words(&self) -> &'a [u32] {
        self.words
    }

    /// Returns the option at `index`, or `None` if `index >= self.len()`.
    ///
    /// Performs zero heap allocations and skips preceding option strings in word steps.
    #[inline]
    pub fn get(&self, index: usize) -> Option<SelectOptionRef<'a>> {
        let count = self.len();
        if index >= count {
            return None;
        }
        let mut pos = 1usize;
        for _ in 0..index {
            // Skip flags word + value string block + label string block.
            pos = pos.checked_add(1)?;
            let vlen = *self.words.get(pos)? as usize;
            pos = pos.checked_add(1)?.checked_add(padded_word_len(vlen))?;
            let llen = *self.words.get(pos)? as usize;
            pos = pos.checked_add(1)?.checked_add(padded_word_len(llen))?;
        }
        let flags = *self.words.get(pos)?;
        pos = pos.checked_add(1)?;
        // SAFETY: `SelectOptionsView` is only constructed from `ValidatedWords<SelectOptions>`,
        // which proved every option's `value` and `label` passed `validate_str_words`.
        let value = unsafe { read_str_words_unchecked(self.words, &mut pos) }?;
        // SAFETY: Same validated invariant as `value`.
        let label = unsafe { read_str_words_unchecked(self.words, &mut pos) }?;
        Some(SelectOptionRef {
            value,
            label,
            disabled: (flags & SELECT_OPTION_FLAG_DISABLED) != 0,
        })
    }

    /// Returns a zero-allocation iterator yielding every [`SelectOptionRef`] in order.
    #[inline]
    pub fn iter(&self) -> SelectOptionsIter<'a> {
        SelectOptionsIter {
            words: self.words,
            pos: 1,
            remaining: self.len(),
        }
    }
}

impl<'a> IntoIterator for SelectOptionsView<'a> {
    type Item = SelectOptionRef<'a>;
    type IntoIter = SelectOptionsIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Zero-allocation iterator over a validated [`SelectOptionsView`].
#[derive(Debug, Clone)]
pub struct SelectOptionsIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for SelectOptionsIter<'a> {
    type Item = SelectOptionRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let flags = *self.words.get(self.pos)?;
        self.pos += 1;
        // SAFETY: `SelectOptionsIter` is only constructed from `SelectOptionsView`, backed by
        // `ValidatedWords<SelectOptions>`, which validated every option's `value` and `label`.
        let value = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        // SAFETY: Same validated invariant as `value`.
        let label = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        self.remaining -= 1;
        Some(SelectOptionRef {
            value,
            label,
            disabled: (flags & SELECT_OPTION_FLAG_DISABLED) != 0,
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for SelectOptionsIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.remaining
    }
}

impl FlatResource for SelectOptions {
    const KIND: Key64 = Key64::of("nv.res.select_options");

    type View<'a> = SelectOptionsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.len() > MAX_SELECT_OPTIONS {
            return false;
        }
        let start = out.len();
        out.push(self.0.len() as u32);
        for item in &self.0 {
            out.push(if item.disabled {
                SELECT_OPTION_FLAG_DISABLED
            } else {
                0
            });
            if !write_str_words(out, &item.value, MAX_SELECT_STR_BYTES)
                || !write_str_words(out, &item.label, MAX_SELECT_STR_BYTES)
            {
                out.truncate(start);
                return false;
            }
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&count_u32) = words.first() else {
            return false;
        };
        let count = count_u32 as usize;
        if count > MAX_SELECT_OPTIONS {
            return false;
        }
        let mut pos = 1usize;
        for _ in 0..count {
            let Some(&flags) = words.get(pos) else {
                return false;
            };
            if (flags & !SELECT_OPTION_FLAG_DISABLED) != 0 {
                return false;
            }
            pos += 1;
            if !validate_str_words(words, &mut pos, MAX_SELECT_STR_BYTES)
                || !validate_str_words(words, &mut pos, MAX_SELECT_STR_BYTES)
            {
                return false;
            }
        }
        pos == words.len()
    }

    #[inline]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        SelectOptionsView {
            words: words.as_slice(),
        }
    }
}
