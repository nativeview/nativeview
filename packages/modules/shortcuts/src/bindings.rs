//! Flat-buffer [`ShortcutBindings`] resource storing active [`PackedShortcutRule`] entries.
//!
//! Layout in `ResourceStore`'s `u32` slab: `[count: u32, meta_0, ch_0, meta_1, ch_1, ...]`.

use nativeview_abi::{Key64, TimestampMs};
use nativeview_store::{FlatResource, ValidatedWords};

use crate::registry::PackedShortcutRule;

/// Maximum number of active shortcut bindings serialized in one [`ShortcutBindings`] blob.
pub const MAX_SHORTCUT_BINDINGS: usize = 256;

/// Header flag on `word[0]` indicating the next `k * 2` words carry per-rule `expires_at_ms: u64`
/// deadlines for the leading `k = (word[0] >> 16) & 0x7FFF` pending-chord continuation rules.
const HAS_PENDING_CHORD_HEADER: u32 = 1 << 31;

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
    /// Exact millisecond expiration timestamps (`> 0`) for the leading `pending_deadlines_ms.len()`
    /// pending-chord continuation / cancel rules (empty when no global chord is pending).
    pub pending_deadlines_ms: Vec<TimestampMs>,
}

impl ShortcutBindings {
    /// Wraps a list of packed shortcut rules into a [`ShortcutBindings`] resource.
    #[inline]
    pub fn new(rules: Vec<PackedShortcutRule>) -> Self {
        Self {
            rules,
            pending_deadlines_ms: Vec::new(),
        }
    }

    /// Wraps packed rules where each leading rule `i < pending_deadlines_ms.len()` expires at
    /// `pending_deadlines_ms[i]` (milliseconds).
    #[inline]
    pub fn with_pending_deadlines(
        rules: Vec<PackedShortcutRule>,
        mut pending_deadlines_ms: Vec<u64>,
    ) -> Self {
        if pending_deadlines_ms.len() > rules.len() {
            pending_deadlines_ms.truncate(rules.len());
        }
        Self {
            rules,
            pending_deadlines_ms: pending_deadlines_ms.into_iter().map(TimestampMs).collect(),
        }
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

    #[inline]
    fn data_offset(self) -> usize {
        1 + self.pending_chord_count() * 2
    }

    /// Returns the number of packed rules stored in this view.
    #[inline]
    pub fn len(self) -> usize {
        let Some(&w0) = self.0.first() else {
            return 0;
        };
        if (w0 & HAS_PENDING_CHORD_HEADER) != 0 {
            (w0 & 0xFFFF) as usize
        } else {
            w0 as usize
        }
    }

    /// Returns how many leading rules in this view carry per-rule pending chord deadlines.
    #[inline]
    pub fn pending_chord_count(self) -> usize {
        let Some(&w0) = self.0.first() else {
            return 0;
        };
        if (w0 & HAS_PENDING_CHORD_HEADER) != 0 {
            ((w0 >> 16) & 0x7FFF) as usize
        } else {
            0
        }
    }

    /// Returns the millisecond expiration timestamp of rule `index`, or `0` if it has no deadline.
    #[inline]
    pub fn pending_deadline_at(self, index: usize) -> u64 {
        let count = self.pending_chord_count();
        if index >= count {
            return 0;
        }
        let off = 1 + index * 2;
        let (Some(&lo), Some(&hi)) = (self.0.get(off), self.0.get(off + 1)) else {
            return 0;
        };
        u64::from(lo) | (u64::from(hi) << 32)
    }

    /// Returns `true` when this view contains zero rules.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Returns the packed rule at `index`, or `None` if out of bounds.
    #[inline]
    pub fn get(self, index: usize) -> Option<PackedShortcutRule> {
        let off = self.data_offset().checked_add(index.checked_mul(2)?)?;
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
        let k = self.pending_chord_count();
        let pending_deadlines_ms = (0..k).map(|i| TimestampMs(self.pending_deadline_at(i))).collect();
        ShortcutBindings {
            rules: self.iter().collect(),
            pending_deadlines_ms,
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
        let pending = self.pending_deadlines_ms.len().min(self.rules.len());
        if pending > 0 {
            out.reserve(1 + pending * 2 + self.rules.len() * 2);
            let header = HAS_PENDING_CHORD_HEADER
                | ((pending as u32) << 16)
                | (self.rules.len() as u32);
            out.push(header);
            for &dl in &self.pending_deadlines_ms[..pending] {
                let raw = dl.raw();
                out.push(raw as u32);
                out.push((raw >> 32) as u32);
            }
        } else {
            out.reserve(1 + self.rules.len() * 2);
            out.push(self.rules.len() as u32);
        }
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
        let Some(&w0) = words.first() else {
            return false;
        };
        let (count, data_start) = if (w0 & HAS_PENDING_CHORD_HEADER) != 0 {
            let count = (w0 & 0xFFFF) as usize;
            let pending = ((w0 >> 16) & 0x7FFF) as usize;
            if pending == 0 || pending > count {
                return false;
            }
            let Some(ds) = pending.checked_mul(2).and_then(|n| n.checked_add(1)) else {
                return false;
            };
            (count, ds)
        } else {
            (w0 as usize, 1usize)
        };
        if count > MAX_SHORTCUT_BINDINGS {
            return false;
        }
        let Some(expected_len) = count.checked_mul(2).and_then(|n| n.checked_add(data_start)) else {
            return false;
        };
        if words.len() != expected_len {
            return false;
        }
        let mut i = data_start;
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
