//! Flat-buffer [`ShortcutBindings`] resource storing active [`PackedShortcutRule`] entries.
//!
//! Layout in `ResourceStore`'s `u32` slab: `[count: u32, meta_0, ch_0, meta_1, ch_1, ...]`.

use nativeview_abi::Key64;
use nativeview_store::{FlatResource, ValidatedWords};

use crate::registry::PackedShortcutRule;

/// Maximum number of active shortcut bindings serialized in one [`ShortcutBindings`] blob.
pub const MAX_SHORTCUT_BINDINGS: usize = 256;

/// Owned list of packed shortcut rules published via [`crate::Shortcuts`].
///
/// # Examples
///
/// ```rust
/// use nativeview_shortcuts::{ModFlags, PhysicalKeyCode, ShortcutBindings, ShortcutSpec};
///
/// let rule = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyS).pack();
/// let bindings = ShortcutBindings::new(vec![rule]);
/// assert_eq!(bindings.len(), 1);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShortcutBindings {
    /// Active [`PackedShortcutRule`]s ordered from highest to lowest dispatch priority.
    pub rules: Vec<PackedShortcutRule>,
}

impl ShortcutBindings {
    /// Wraps a list of packed shortcut rules into a [`ShortcutBindings`] resource.
    #[inline]
    pub fn new(rules: Vec<PackedShortcutRule>) -> Self {
        Self { rules }
    }

    /// Returns `true` when there are no shortcut rules.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Returns the number of packed shortcut rules.
    #[inline]
    pub fn len(&self) -> usize {
        self.rules.len()
    }
}

/// Zero-copy borrowed view over validated [`ShortcutBindings`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutBindingsView<'a>(&'a [u32]);

impl<'a> ShortcutBindingsView<'a> {
    /// Empty bindings view containing zero rules.
    pub const EMPTY: Self = Self(&[]);

    /// Returns the number of packed rules stored in this view.
    #[inline]
    pub fn len(self) -> usize {
        self.0.first().copied().unwrap_or(0) as usize
    }

    /// Returns `true` when this view contains zero rules.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Returns the packed rule at `index`, or `None` if out of bounds.
    #[inline]
    pub fn get(self, index: usize) -> Option<PackedShortcutRule> {
        let off = 1usize.checked_add(index.checked_mul(2)?)?;
        let meta = *self.0.get(off)?;
        let ch = *self.0.get(off + 1)?;
        Some(PackedShortcutRule { meta, ch })
    }

    /// Returns a zero-allocation iterator over every [`PackedShortcutRule`] in this view.
    #[inline]
    pub fn iter(self) -> ShortcutBindingsIter<'a> {
        ShortcutBindingsIter {
            view: self,
            index: 0,
            len: self.len(),
        }
    }

    /// Materializes an owned [`ShortcutBindings`] copy from this borrowed view.
    pub fn to_owned(self) -> ShortcutBindings {
        ShortcutBindings {
            rules: self.iter().collect(),
        }
    }
}

/// Zero-allocation iterator over [`PackedShortcutRule`] entries in a [`ShortcutBindingsView`].
#[derive(Debug, Clone)]
pub struct ShortcutBindingsIter<'a> {
    view: ShortcutBindingsView<'a>,
    index: usize,
    len: usize,
}

impl Iterator for ShortcutBindingsIter<'_> {
    type Item = PackedShortcutRule;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.len {
            return None;
        }
        let item = self.view.get(self.index)?;
        self.index += 1;
        Some(item)
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        let rem = self.len.saturating_sub(self.index);
        (rem, Some(rem))
    }
}

impl ExactSizeIterator for ShortcutBindingsIter<'_> {}

impl FlatResource for ShortcutBindings {
    const KIND: Key64 = Key64::of("nv.res.shortcut_bindings");
    type View<'a> = ShortcutBindingsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.rules.len() > MAX_SHORTCUT_BINDINGS {
            return false;
        }
        let start = out.len();
        out.reserve(1 + self.rules.len() * 2);
        out.push(self.rules.len() as u32);
        for &rule in &self.rules {
            if !rule.is_valid() {
                out.truncate(start);
                return false;
            }
            out.push(rule.meta);
            out.push(rule.ch);
        }
        true
    }

    fn validate(words: &[u32]) -> bool {
        let Some(&raw_count) = words.first() else {
            return false;
        };
        let count = raw_count as usize;
        if count > MAX_SHORTCUT_BINDINGS {
            return false;
        }
        let Some(expected_len) = count.checked_mul(2).and_then(|n| n.checked_add(1)) else {
            return false;
        };
        if words.len() != expected_len {
            return false;
        }
        let mut i = 1usize;
        while i < words.len() {
            let rule = PackedShortcutRule {
                meta: words[i],
                ch: words[i + 1],
            };
            if !rule.is_valid() {
                return false;
            }
            i += 2;
        }
        true
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> ShortcutBindingsView<'_> {
        ShortcutBindingsView(words.as_slice())
    }
}
