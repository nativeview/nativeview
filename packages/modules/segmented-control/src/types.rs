//! Flat [`SegmentedOptions`] resource (`nv.res.segmented_options`), [`SegmentedControlEvent`] ABI,
//! and zero-allocation index and navigation helpers for [`crate::SegmentedControl`].

use nativeview_abi::{EventEnum, Key64, NvAbi};
use nativeview_store::{
    FlatResource, ValidatedWords, padded_word_len, read_str_words_unchecked, validate_str_words,
    write_str_words,
};

/// Maximum number of segments permitted in a single [`SegmentedOptions`] resource.
pub const MAX_SEGMENTS: usize = 32;

/// Maximum UTF-8 byte length permitted for any segment `value` or `label`.
pub const MAX_SEGMENT_STR_BYTES: usize = 1024;

/// Segment option flags bit 0: segment is disabled and cannot be selected.
pub const SEGMENT_OPTION_FLAG_DISABLED: u32 = 1 << 0;

/// Sentinel `u32` payload indicating no segment is selected (`None`).
pub const SEGMENT_NONE: u32 = u32::MAX;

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
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SegmentOptionItem {
    /// Machine-readable segment value reported on selection.
    pub value: String,
    /// Human-readable segment label displayed to the user.
    pub label: String,
    /// Whether this segment is disabled.
    pub disabled: bool,
}

impl SegmentOptionItem {
    /// Creates an enabled segment with `value` and display `label`.
    #[inline]
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }

    /// Sets whether this segment is disabled.
    #[inline]
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// Zero-copy borrowed reference to a single segment inside [`SegmentedOptionsView`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SegmentOptionRef<'a> {
    /// Machine-readable segment value.
    pub value: &'a str,
    /// Human-readable segment label.
    pub label: &'a str,
    /// Whether this segment is disabled.
    pub disabled: bool,
}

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
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct SegmentedOptions(pub Vec<SegmentOptionItem>);

impl SegmentedOptions {
    /// Creates a new [`SegmentedOptions`] resource from `items`.
    #[inline]
    #[must_use]
    pub fn new(items: Vec<SegmentOptionItem>) -> Self {
        Self(items)
    }

    /// Returns the underlying segment slice.
    #[inline]
    pub fn items(&self) -> &[SegmentOptionItem] {
        &self.0
    }

    /// Every segment label, one per line ([`nativeview_store::lines::join_lines`]): the
    /// `SegmentedControl::sizing_labels` row field segments are sized to fit.
    #[must_use]
    pub fn sizing_labels(&self) -> String {
        nativeview_store::lines::join_lines(self.0.iter().map(|o| o.label.as_str()))
    }

    /// Number of segments in the list.
    #[inline]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` when there are no segments.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<Vec<SegmentOptionItem>> for SegmentedOptions {
    #[inline]
    fn from(items: Vec<SegmentOptionItem>) -> Self {
        Self(items)
    }
}

impl FromIterator<SegmentOptionItem> for SegmentedOptions {
    fn from_iter<T: IntoIterator<Item = SegmentOptionItem>>(iter: T) -> Self {
        Self(iter.into_iter().collect())
    }
}

/// Zero-copy, zero-allocation borrowed view over a validated [`SegmentedOptions`] word buffer.
#[derive(Debug, Clone, Copy)]
pub struct SegmentedOptionsView<'a> {
    words: &'a [u32],
}

impl<'a> SegmentedOptionsView<'a> {
    /// Number of segments encoded in this resource.
    #[inline]
    pub fn len(&self) -> usize {
        self.words.first().copied().unwrap_or(0) as usize
    }

    /// Returns `true` when this resource contains zero segments.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Underlying validated `u32` word buffer.
    #[inline]
    pub fn as_words(&self) -> &'a [u32] {
        self.words
    }

    /// Returns the segment at `index`, or `None` if `index >= self.len()`.
    ///
    /// Performs zero heap allocations and skips preceding segment strings in word steps.
    #[inline]
    pub fn get(&self, index: usize) -> Option<SegmentOptionRef<'a>> {
        let count = self.len();
        if index >= count {
            return None;
        }
        let mut pos = 1usize;
        for _ in 0..index {
            pos = pos.checked_add(1)?;
            let vlen = *self.words.get(pos)? as usize;
            pos = pos.checked_add(1)?.checked_add(padded_word_len(vlen))?;
            let llen = *self.words.get(pos)? as usize;
            pos = pos.checked_add(1)?.checked_add(padded_word_len(llen))?;
        }
        let flags = *self.words.get(pos)?;
        pos = pos.checked_add(1)?;
        // SAFETY: `SegmentedOptionsView` is only constructed from
        // `ValidatedWords<SegmentedOptions>`, which proved every segment's `value` and `label`
        // passed `validate_str_words`.
        let value = unsafe { read_str_words_unchecked(self.words, &mut pos) }?;
        // SAFETY: Same validated invariant as `value`.
        let label = unsafe { read_str_words_unchecked(self.words, &mut pos) }?;
        Some(SegmentOptionRef {
            value,
            label,
            disabled: (flags & SEGMENT_OPTION_FLAG_DISABLED) != 0,
        })
    }

    /// Returns a 32-bit bitmask where bit `i` is set iff segment `i` is disabled.
    #[inline]
    pub fn disabled_mask(&self) -> u32 {
        let mut mask = 0u32;
        for (i, seg) in self.iter().enumerate() {
            if i < 32 && seg.disabled {
                mask |= 1u32 << i;
            }
        }
        mask
    }

    /// Returns a zero-allocation iterator yielding every [`SegmentOptionRef`] in order.
    #[inline]
    pub fn iter(&self) -> SegmentedOptionsIter<'a> {
        SegmentedOptionsIter {
            words: self.words,
            pos: 1,
            remaining: self.len(),
        }
    }
}

impl<'a> IntoIterator for SegmentedOptionsView<'a> {
    type Item = SegmentOptionRef<'a>;
    type IntoIter = SegmentedOptionsIter<'a>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Zero-allocation iterator over a validated [`SegmentedOptionsView`].
#[derive(Debug, Clone)]
pub struct SegmentedOptionsIter<'a> {
    words: &'a [u32],
    pos: usize,
    remaining: usize,
}

impl<'a> Iterator for SegmentedOptionsIter<'a> {
    type Item = SegmentOptionRef<'a>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining == 0 {
            return None;
        }
        let flags = *self.words.get(self.pos)?;
        self.pos += 1;
        // SAFETY: `SegmentedOptionsIter` is only constructed from `SegmentedOptionsView`, backed by
        // `ValidatedWords<SegmentedOptions>`, which validated every segment's `value` and `label`.
        let value = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        // SAFETY: Same validated invariant as `value`.
        let label = unsafe { read_str_words_unchecked(self.words, &mut self.pos) }?;
        self.remaining -= 1;
        Some(SegmentOptionRef {
            value,
            label,
            disabled: (flags & SEGMENT_OPTION_FLAG_DISABLED) != 0,
        })
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.remaining, Some(self.remaining))
    }
}

impl ExactSizeIterator for SegmentedOptionsIter<'_> {
    #[inline]
    fn len(&self) -> usize {
        self.remaining
    }
}

impl FlatResource for SegmentedOptions {
    const KIND: Key64 = Key64::of("nv.res.segmented_options");

    type View<'a> = SegmentedOptionsView<'a>;

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        if self.0.len() > MAX_SEGMENTS {
            return false;
        }
        let start = out.len();
        out.push(self.0.len() as u32);
        for item in &self.0 {
            out.push(if item.disabled {
                SEGMENT_OPTION_FLAG_DISABLED
            } else {
                0
            });
            if !write_str_words(out, &item.value, MAX_SEGMENT_STR_BYTES)
                || !write_str_words(out, &item.label, MAX_SEGMENT_STR_BYTES)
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
        if count > MAX_SEGMENTS {
            return false;
        }
        let mut pos = 1usize;
        for _ in 0..count {
            let Some(&flags) = words.get(pos) else {
                return false;
            };
            if (flags & !SEGMENT_OPTION_FLAG_DISABLED) != 0 {
                return false;
            }
            pos += 1;
            if !validate_str_words(words, &mut pos, MAX_SEGMENT_STR_BYTES)
                || !validate_str_words(words, &mut pos, MAX_SEGMENT_STR_BYTES)
            {
                return false;
            }
        }
        pos == words.len()
    }

    #[inline]
    fn view<'a>(words: ValidatedWords<'a, Self>) -> Self::View<'a> {
        SegmentedOptionsView {
            words: words.as_slice(),
        }
    }
}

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
