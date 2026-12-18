//! Labeled option list flat resource ([`OptionList`]): the shared wire format of choice controls
//! (select, segmented control).
//!
//! Layout: `[count, (flags, value str block, label str block) * count]`, where a str block is
//! [`write_str_words`]' length word plus padded UTF-8 bytes and `flags` holds only
//! [`OPTION_FLAG_DISABLED`].

use core::marker::PhantomData;

use nativeview_abi::Key64;

use super::ingress::{
    padded_word_len, read_str_words_unchecked, validate_str_words, write_str_words, FlatResource,
    ValidatedWords,
};

/// Option flag: the option cannot be chosen.
pub const OPTION_FLAG_DISABLED: u32 = 1 << 0;

/// Resource kind and limits of one [`OptionList`] flavor.
pub trait OptionListKind: 'static + core::fmt::Debug + Clone + Eq + core::hash::Hash {
    /// Flat resource kind.
    const KIND: Key64;
    /// Most options an encoded list may hold.
    const MAX_ITEMS: usize;
    /// Most UTF-8 bytes of one `value` or `label`.
    const MAX_STR_BYTES: usize;
}

/// Owned option.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OptionItem {
    /// Machine-readable value reported on selection.
    pub value: String,
    /// Human-readable label.
    pub label: String,
    /// Whether the option cannot be chosen.
    pub disabled: bool,
}

impl OptionItem {
    /// An enabled option.
    #[inline]
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self { value: value.into(), label: label.into(), disabled: false }
    }

    /// Sets whether the option is disabled.
    #[inline]
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Borrowed option read from an encoded list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OptionRef<'a> {
    /// Machine-readable value.
    pub value: &'a str,
    /// Human-readable label.
    pub label: &'a str,
    /// Whether the option cannot be chosen.
    pub disabled: bool,
}

/// Owned option list of flavor `K`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OptionList<K: OptionListKind> {
    items: Vec<OptionItem>,
    kind: PhantomData<K>,
}

impl<K: OptionListKind> Default for OptionList<K> {
    #[inline]
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl<K: OptionListKind> OptionList<K> {
    /// A list of `items`.
    #[inline]
    #[must_use]
    pub const fn new(items: Vec<OptionItem>) -> Self {
        Self { items, kind: PhantomData }
    }

    /// The options.
    #[inline]
    pub fn items(&self) -> &[OptionItem] {
        &self.items
    }

    /// Number of options.
    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` without options.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Every label on its own line, for intrinsic sizing to the widest label.
    #[must_use]
    pub fn sizing_labels(&self) -> String {
        crate::lines::join_lines(self.items.iter().map(|o| o.label.as_str()))
    }
}

impl<K: OptionListKind> From<Vec<OptionItem>> for OptionList<K> {
    #[inline]
    fn from(items: Vec<OptionItem>) -> Self {
        Self::new(items)
    }
}

impl<K: OptionListKind> FromIterator<OptionItem> for OptionList<K> {
    fn from_iter<T: IntoIterator<Item = OptionItem>>(iter: T) -> Self {
        Self::new(iter.into_iter().collect())
    }
}

/// Zero-copy view of a validated encoded option list.
#[derive(Debug, Clone, Copy)]
pub struct OptionListView<'a> {
    words: &'a [u32],
}

impl<'a> OptionListView<'a> {
    /// Number of encoded options.
    #[inline]
    pub fn len(&self) -> usize {
        self.words.first().copied().unwrap_or(0) as usize
    }

    /// Returns `true` without options.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The raw validated words.
    #[inline]
    pub fn as_words(&self) -> &'a [u32] {
        self.words
    }

    /// The option at `index` (skips preceding options in word steps, zero allocations).
    #[inline]
    pub fn get(&self, index: usize) -> Option<OptionRef<'a>> {
        if index >= self.len() {
            return None;
        }
        let mut pos = 1usize;
        for _ in 0..index {
            // Skip the flags word, then the value and label str blocks.
            pos = pos.checked_add(1)?;
            for _ in 0..2 {
                let len = *self.words.get(pos)? as usize;
                pos = pos.checked_add(1)?.checked_add(padded_word_len(len))?;
            }
        }
        read_option(self.words, &mut pos)
    }

    /// Bitmask with bit `i` set iff option `i` (of the first 32) is disabled.
    #[inline]
    pub fn disabled_mask(&self) -> u32 {
        self.iter()
            .take(32)
            .enumerate()
            .fold(0, |mask, (i, o)| if o.disabled { mask | 1 << i } else { mask })
    }

    /// Iterates the options in order.
    #[inline]
    pub fn iter(&self) -> OptionListIter<'a> {
        OptionListIter { words: self.words, pos: 1, remaining: self.len() }
    }
}

/// Reads the option starting at `*pos` of validated `words`.
#[inline]
fn read_option<'a>(words: &'a [u32], pos: &mut usize) -> Option<OptionRef<'a>> {
    let flags = *words.get(*pos)?;
    *pos += 1;
    // SAFETY: views and iterators are only built from `ValidatedWords<OptionList<_>>`, which
    // proved every option's `value` and `label` passed `validate_str_words`.
    let value = unsafe { read_str_words_unchecked(words, pos) }?;
    // SAFETY: same validated invariant as `value`.
    let label = unsafe { read_str_words_unchecked(words, pos) }?;
    Some(OptionRef { value, label, disabled: (flags & OPTION_FLAG_DISABLED) != 0 })
}

impl<'a> IntoIterator for OptionListView<'a> {
    type Item = OptionRef<'a>;
    type IntoIter = OptionListIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Iterator over an [`OptionListView`].
#[derive(Debug, Clone)]
pub struct OptionListIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for OptionListIter<'a> {
    type Item = OptionRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let option = read_option(self.words, &mut self.pos)?;
        self.remaining -= 1;
        Some(option)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for OptionListIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.remaining
    }
}

impl<K: OptionListKind> FlatResource for OptionList<K> {
    const KIND: Key64 = K::KIND;

    type View<'a> = OptionListView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.items.len() > K::MAX_ITEMS {
            return false;
        }
        let start = out.len();
        out.push(self.items.len() as u32);
        for item in &self.items {
            out.push(if item.disabled { OPTION_FLAG_DISABLED } else { 0 });
            if !write_str_words(out, &item.value, K::MAX_STR_BYTES)
                || !write_str_words(out, &item.label, K::MAX_STR_BYTES)
            {
                out.truncate(start);
                return false;
            }
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&count) = words.first() else {
            return false;
        };
        if count as usize > K::MAX_ITEMS {
            return false;
        }
        let mut pos = 1usize;
        for _ in 0..count {
            let Some(&flags) = words.get(pos) else {
                return false;
            };
            if (flags & !OPTION_FLAG_DISABLED) != 0 {
                return false;
            }
            pos += 1;
            if !validate_str_words(words, &mut pos, K::MAX_STR_BYTES)
                || !validate_str_words(words, &mut pos, K::MAX_STR_BYTES)
            {
                return false;
            }
        }
        pos == words.len()
    }

    #[inline]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        OptionListView { words: words.as_slice() }
    }
}
