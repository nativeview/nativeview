//! Flat 4-byte-aligned [`FlatResource`] for Lottie 2.0 property slot overrides
//! (`nv.res.lottie_slots`, magic `"NVLS"`) and zero-copy O(log N) [`LottieSlotOverridesView`].

use std::sync::Arc;

use nativeview_abi::{ColorRgba, Key64};
use nativeview_store::{words_as_le_bytes, FlatResource, PrevalidatedWords, ValidatedWords};

use crate::policy::{
    LOTTIE_MAX_SLOT_OVERRIDES, LOTTIE_SLOTS_ENTRY_WORDS, LOTTIE_SLOTS_HEADER_WORDS,
    LOTTIE_SLOTS_MAGIC, LOTTIE_SLOTS_VERSION, LOTTIE_SLOT_COLOR, LOTTIE_SLOT_SCALAR,
    LOTTIE_SLOT_VEC2, LOTTIE_SLOT_VEC4,
};

/// Stable `FlatResource::KIND` key for [`LottieSlotOverrides`] (`Key64::of("nv.res.lottie_slots")`).
pub const LOTTIE_SLOTS_KIND: Key64 = Key64::of("nv.res.lottie_slots");

/// Trait converting a Lottie slot/marker identifier (`&str`, `String`, or [`Key64`]) to [`Key64`].
pub trait IntoLottieKey {
    /// Converts `self` into a deterministic [`Key64`].
    fn into_lottie_key(self) -> Key64;
}

impl IntoLottieKey for Key64 {
    #[inline]
    fn into_lottie_key(self) -> Key64 {
        self
    }
}

impl IntoLottieKey for &str {
    #[inline]
    fn into_lottie_key(self) -> Key64 {
        Key64::of(self)
    }
}

impl IntoLottieKey for &String {
    #[inline]
    fn into_lottie_key(self) -> Key64 {
        Key64::of(self.as_str())
    }
}

impl IntoLottieKey for String {
    #[inline]
    fn into_lottie_key(self) -> Key64 {
        Key64::of(self.as_str())
    }
}

/// Computes the `ResourceStore` dedup hash matching `FlatResource` (`xxh64(le_bytes, KIND.0)`).
#[inline]
#[must_use]
pub fn compute_lottie_slots_resource_hash(words: &[u32]) -> u64 {
    nativeview_hash::xxh64(words_as_le_bytes(words), LOTTIE_SLOTS_KIND.0)
}

/// Strictly validates a raw `nv.res.lottie_slots` (`"NVLS"`) flat word slice.
#[must_use]
pub fn validate_lottie_slot_overrides_words(words: &[u32]) -> bool {
    if words.len() < LOTTIE_SLOTS_HEADER_WORDS {
        return false;
    }
    if words[0] != LOTTIE_SLOTS_MAGIC || words[1] != LOTTIE_SLOTS_VERSION {
        return false;
    }
    let count = words[2] as usize;
    if count > LOTTIE_MAX_SLOT_OVERRIDES {
        return false;
    }
    let Some(expected_len) = count
        .checked_mul(LOTTIE_SLOTS_ENTRY_WORDS)
        .and_then(|n| n.checked_add(LOTTIE_SLOTS_HEADER_WORDS))
    else {
        return false;
    };
    if words.len() != expected_len {
        return false;
    }
    let mut prev_key: Option<u64> = None;
    for i in 0..count {
        let base = LOTTIE_SLOTS_HEADER_WORDS + i * LOTTIE_SLOTS_ENTRY_WORDS;
        let key = u64::from(words[base]) | (u64::from(words[base + 1]) << 32);
        if prev_key.is_some_and(|p| key <= p) {
            return false;
        }
        prev_key = Some(key);
        let kind = words[base + 2];
        if kind > LOTTIE_SLOT_VEC4 {
            return false;
        }
        for c in 0..4 {
            if !f32::from_bits(words[base + 3 + c]).is_finite() {
                return false;
            }
        }
    }
    true
}

/// Builder for constructing a canonical, sorted [`LottieSlotOverrides`] resource.
#[derive(Debug, Clone, Default)]
pub struct LottieSlotOverridesBuilder {
    entries: Vec<(u64, u32, [f32; 4])>,
}

impl LottieSlotOverridesBuilder {
    /// Creates an empty slot overrides builder.
    #[inline]
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    fn insert(&mut self, key: Key64, kind: u32, vals: [f32; 4]) {
        let safe = [
            if vals[0].is_finite() { vals[0] } else { 0.0 },
            if vals[1].is_finite() { vals[1] } else { 0.0 },
            if vals[2].is_finite() { vals[2] } else { 0.0 },
            if vals[3].is_finite() { vals[3] } else { 0.0 },
        ];
        if let Some(existing) = self.entries.iter_mut().find(|e| e.0 == key.0) {
            existing.1 = kind;
            existing.2 = safe;
        } else if self.entries.len() < LOTTIE_MAX_SLOT_OVERRIDES {
            self.entries.push((key.0, kind, safe));
        }
    }

    /// Overrides a color slot (`LOTTIE_SLOT_COLOR`) with normalized `[r/255, g/255, b/255, a/255]`.
    #[must_use]
    pub fn with_color(mut self, key: impl IntoLottieKey, color: ColorRgba) -> Self {
        self.insert(
            key.into_lottie_key(),
            LOTTIE_SLOT_COLOR,
            [
                f32::from(color.r) / 255.0,
                f32::from(color.g) / 255.0,
                f32::from(color.b) / 255.0,
                f32::from(color.a) / 255.0,
            ],
        );
        self
    }

    /// Overrides a 1D scalar slot (`LOTTIE_SLOT_SCALAR`).
    #[must_use]
    pub fn with_scalar(mut self, key: impl IntoLottieKey, value: f32) -> Self {
        self.insert(
            key.into_lottie_key(),
            LOTTIE_SLOT_SCALAR,
            [value, 0.0, 0.0, 0.0],
        );
        self
    }

    /// Overrides a 2D vector slot (`LOTTIE_SLOT_VEC2`).
    #[must_use]
    pub fn with_vec2(mut self, key: impl IntoLottieKey, value: [f32; 2]) -> Self {
        self.insert(
            key.into_lottie_key(),
            LOTTIE_SLOT_VEC2,
            [value[0], value[1], 0.0, 0.0],
        );
        self
    }

    /// Overrides a 4D vector slot (`LOTTIE_SLOT_VEC4`).
    #[must_use]
    pub fn with_vec4(mut self, key: impl IntoLottieKey, value: [f32; 4]) -> Self {
        self.insert(key.into_lottie_key(), LOTTIE_SLOT_VEC4, value);
        self
    }

    /// Sorts entries by [`Key64`] and finalizes into a validated [`LottieSlotOverrides`].
    #[must_use]
    pub fn build(mut self) -> LottieSlotOverrides {
        self.entries.sort_unstable_by_key(|e| e.0);
        let count = self.entries.len().min(LOTTIE_MAX_SLOT_OVERRIDES);
        let mut words =
            Vec::with_capacity(LOTTIE_SLOTS_HEADER_WORDS + count * LOTTIE_SLOTS_ENTRY_WORDS);
        words.extend_from_slice(&[LOTTIE_SLOTS_MAGIC, LOTTIE_SLOTS_VERSION, count as u32, 0]);
        for &(key, kind, vals) in &self.entries[..count] {
            words.extend_from_slice(&[
                key as u32,
                (key >> 32) as u32,
                kind,
                vals[0].to_bits(),
                vals[1].to_bits(),
                vals[2].to_bits(),
                vals[3].to_bits(),
            ]);
        }
        let arc: Arc<[u32]> = Arc::from(words);
        let resource_hash = compute_lottie_slots_resource_hash(&arc);
        LottieSlotOverrides {
            words: arc,
            resource_hash,
        }
    }
}

impl From<LottieSlotOverridesBuilder> for LottieSlotOverrides {
    #[inline]
    fn from(builder: LottieSlotOverridesBuilder) -> Self {
        builder.build()
    }
}

/// Immutable, sorted, flat [`FlatResource`] carrying Lottie 2.0 property slot overrides
/// (`nv.res.lottie_slots`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LottieSlotOverrides {
    words: Arc<[u32]>,
    resource_hash: u64,
}

impl Default for LottieSlotOverrides {
    #[inline]
    fn default() -> Self {
        Self::empty()
    }
}

impl LottieSlotOverrides {
    /// Starts a new [`LottieSlotOverridesBuilder`].
    #[allow(clippy::new_ret_no_self)]
    #[inline]
    #[must_use]
    pub const fn new() -> LottieSlotOverridesBuilder {
        LottieSlotOverridesBuilder::new()
    }

    /// Returns an empty [`LottieSlotOverrides`] with zero entries.
    #[must_use]
    pub fn empty() -> Self {
        LottieSlotOverridesBuilder::new().build()
    }

    /// Validates and wraps raw canonical `nv.res.lottie_slots` words; returns `None` if invalid.
    #[must_use]
    pub fn from_words(words: &[u32]) -> Option<Self> {
        if !validate_lottie_slot_overrides_words(words) {
            return None;
        }
        let arc: Arc<[u32]> = Arc::from(words);
        let resource_hash = compute_lottie_slots_resource_hash(&arc);
        Some(Self {
            words: arc,
            resource_hash,
        })
    }

    /// Raw canonical `u32` words backing this resource.
    #[inline]
    #[must_use]
    pub fn as_words(&self) -> &[u32] {
        &self.words
    }

    /// Zero-copy borrowed [`LottieSlotOverridesView`] over this resource's flat word slab.
    #[inline]
    #[must_use]
    pub fn view(&self) -> LottieSlotOverridesView<'_> {
        LottieSlotOverridesView(&self.words)
    }
}

/// Zero-copy borrowed view over validated flat [`LottieSlotOverrides`] words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LottieSlotOverridesView<'a>(pub(crate) &'a [u32]);

impl<'a> LottieSlotOverridesView<'a> {
    /// Raw validated words backing this view.
    #[inline(always)]
    #[must_use]
    pub const fn words(self) -> &'a [u32] {
        self.0
    }

    /// Number of slot override entries.
    #[inline(always)]
    #[must_use]
    pub const fn len(self) -> usize {
        self.0[2] as usize
    }

    /// Returns `true` when there are no slot override entries.
    #[inline(always)]
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Binary-searches for `key` in O(log N) and returns `(kind, [v0, v1, v2, v3])`.
    #[inline]
    #[must_use]
    pub fn get(self, key: Key64) -> Option<(u32, [f32; 4])> {
        let count = self.len();
        if count == 0 {
            return None;
        }
        let target = key.0;
        let mut lo = 0usize;
        let mut hi = count;
        while lo < hi {
            let mid = lo + ((hi - lo) >> 1);
            let base = LOTTIE_SLOTS_HEADER_WORDS + mid * LOTTIE_SLOTS_ENTRY_WORDS;
            let k = u64::from(self.0[base]) | (u64::from(self.0[base + 1]) << 32);
            if k == target {
                return Some((
                    self.0[base + 2],
                    [
                        f32::from_bits(self.0[base + 3]),
                        f32::from_bits(self.0[base + 4]),
                        f32::from_bits(self.0[base + 5]),
                        f32::from_bits(self.0[base + 6]),
                    ],
                ));
            }
            if k < target {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        None
    }

    /// Convenience lookup by slot string name (`Key64::of(name)`).
    #[inline]
    #[must_use]
    pub fn get_by_name(self, name: &str) -> Option<(u32, [f32; 4])> {
        self.get(Key64::of(name))
    }
}

impl FlatResource for LottieSlotOverrides {
    const KIND: Key64 = LOTTIE_SLOTS_KIND;
    type View<'a> = LottieSlotOverridesView<'a>;

    #[inline]
    fn validated_words_with_hash(&self) -> Option<PrevalidatedWords<'_, Self>> {
        // SAFETY: `LottieSlotOverrides` is only constructed from validated words with
        // `resource_hash` computed using `Self::KIND.0`, and embeds zero child `ResourceId`s.
        Some(unsafe { PrevalidatedWords::new_unchecked(&self.words, self.resource_hash) })
    }

    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        out.extend_from_slice(&self.words);
        true
    }

    #[inline]
    fn validate(words: &[u32]) -> bool {
        validate_lottie_slot_overrides_words(words)
    }

    #[inline(always)]
    fn view(words: ValidatedWords<'_, Self>) -> LottieSlotOverridesView<'_> {
        LottieSlotOverridesView(words.as_slice())
    }
}
