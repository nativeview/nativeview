//! Self-contained trailing stop-pool wire codec for [`EasingCurve::LinearStops`] shared by
//! `Transitions`, `Animations`, `PresenceMotion`, and `ScrollAnimations` flat resources.
//!
//! When no `LinearStops` easing appears in a resource, the trailing pool is empty and the wire
//! encoding stays bit-for-bit identical to the pre-existing format. When one or more
//! `LinearStops` easings appear, each 4-word easing payload stores `[stop_offset, stop_count, 0, 0]`
//! (word offset into the trailing pool and stop count) and the deduplicated `[input_bits,
//! output_bits]` stop pairs are appended after the resource body.

use nativeview_abi::DurationMs;
use nativeview_physics::{EasingCurve, LinearCurve, LinearStop, MAX_LINEAR_STOPS};

use crate::table::{
    decode_non_linear_easing_words, encode_non_linear_easing_words, TransitionProperty,
    TransitionSpec, TRANSITION_STRIDE,
};

/// Wire easing tag for [`EasingCurve::LinearStops`].
pub(crate) const EASING_LINEAR_STOPS: u32 = 8;

/// Maximum trailing linear stop-pool size in `u32` words (`32,768` stops / 256 KiB).
pub(crate) const MAX_LINEAR_POOL_WORDS: usize = 65_536;

#[inline]
fn canon_bits(v: f32) -> u32 {
    if !v.is_finite() || v == 0.0 { 0.0f32.to_bits() } else { v.to_bits() }
}

/// Accumulates deduplicated `[input_bits, output_bits]` word pairs for one `FlatResource` write.
#[derive(Default)]
pub(crate) struct LinearStopPoolWriter {
    words: Vec<u32>,
    entries: Vec<(u32, u32)>,
}

impl LinearStopPoolWriter {
    #[inline]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    #[inline]
    pub(crate) fn words(&self) -> &[u32] {
        &self.words
    }

    /// Encodes `curve` into the trailing pool (reusing an identical earlier entry if present) and
    /// returns the 4-word payload `[stop_offset, stop_count, 0, 0]`.
    pub(crate) fn push_curve(&mut self, curve: LinearCurve) -> [u32; 4] {
        let stops = curve.sanitized().stops();
        let count = stops.len() as u32;
        for &(off, cnt) in &self.entries {
            if cnt == count && stops_match_words(stops, &self.words[off as usize..off as usize + (cnt as usize) * 2]) {
                return [off, cnt, 0, 0];
            }
        }
        let offset = self.words.len() as u32;
        self.words.reserve(stops.len() * 2);
        for s in stops {
            self.words.push(canon_bits(s.input));
            self.words.push(canon_bits(s.output));
        }
        self.entries.push((offset, count));
        [offset, count, 0, 0]
    }
}

#[inline]
fn stops_match_words(stops: &[LinearStop], words: &[u32]) -> bool {
    stops.len() * 2 == words.len()
        && stops
            .iter()
            .zip(words.as_chunks::<2>().0)
            .all(|(s, &[ib, ob])| canon_bits(s.input) == ib && canon_bits(s.output) == ob)
}

/// Validates every word in `slice` as monotonic finite `[input_bits, output_bits]` pairs.
pub(crate) fn validate_linear_stop_words(slice: &[u32]) -> bool {
    let count = slice.len() / 2;
    if !(2..=MAX_LINEAR_STOPS).contains(&count) || !slice.len().is_multiple_of(2) {
        return false;
    }
    let mut prev = f32::NEG_INFINITY;
    for &[in_bits, out_bits] in slice.as_chunks::<2>().0 {
        let input = f32::from_bits(in_bits);
        let output = f32::from_bits(out_bits);
        if !input.is_finite() || !output.is_finite() || input < prev {
            return false;
        }
        prev = input;
    }
    true
}

/// Strict zero-allocation validator for a trailing linear stop pool.
///
/// Enforces exact coverage: every new stop table starts at `cursor` (or reuses an earlier
/// validated range within `..cursor`), and [`Self::finish`] requires `cursor == pool.len()`,
/// rejecting both truncated ranges and orphan trailing garbage words.
pub(crate) struct LinearStopPoolValidator<'a> {
    pool: &'a [u32],
    cursor: usize,
}

impl<'a> LinearStopPoolValidator<'a> {
    #[inline]
    pub(crate) fn new(pool: &'a [u32]) -> Option<Self> {
        if pool.len() > MAX_LINEAR_POOL_WORDS || !pool.len().is_multiple_of(2) {
            return None;
        }
        Some(Self { pool, cursor: 0 })
    }

    pub(crate) fn validate_payload(&mut self, payload: [u32; 4]) -> bool {
        if payload[2] != 0 || payload[3] != 0 {
            return false;
        }
        let offset = payload[0] as usize;
        let count = payload[1] as usize;
        if !(2..=MAX_LINEAR_STOPS).contains(&count) {
            return false;
        }
        let Some(word_len) = count.checked_mul(2) else {
            return false;
        };
        let Some(end) = offset.checked_add(word_len) else {
            return false;
        };
        if end > self.pool.len() || (offset != self.cursor && end > self.cursor) {
            return false;
        }
        let Some(slice) = self.pool.get(offset..end) else {
            return false;
        };
        if !validate_linear_stop_words(slice) {
            return false;
        }
        if offset == self.cursor {
            self.cursor = end;
        }
        true
    }

    #[inline]
    pub(crate) fn finish(self) -> bool {
        self.cursor == self.pool.len()
    }
}

#[inline]
pub(crate) fn encode_easing_words_pooled(
    easing: EasingCurve,
    pool: &mut LinearStopPoolWriter,
) -> (u32, [u32; 4]) {
    if let EasingCurve::LinearStops(curve) = easing.sanitized() {
        (EASING_LINEAR_STOPS, pool.push_curve(curve))
    } else {
        encode_non_linear_easing_words(easing)
    }
}

#[inline]
pub(crate) fn decode_easing_words_pooled(
    tag: u32,
    payload: [u32; 4],
    pool: &[u32],
) -> Option<EasingCurve> {
    if tag != EASING_LINEAR_STOPS {
        return decode_non_linear_easing_words(tag, payload);
    }
    if payload[2] != 0 || payload[3] != 0 {
        return None;
    }
    let offset = payload[0] as usize;
    let count = payload[1] as usize;
    let word_len = count.checked_mul(2)?;
    let end = offset.checked_add(word_len)?;
    let slice = pool.get(offset..end)?;
    LinearCurve::intern_words(slice).map(EasingCurve::LinearStops)
}

#[inline]
pub(crate) fn decode_easing_words_bytes_pooled(
    tag: u32,
    payload: [u32; 4],
    pool_bytes: &[u8],
) -> Option<EasingCurve> {
    if tag != EASING_LINEAR_STOPS {
        return decode_non_linear_easing_words(tag, payload);
    }
    if payload[2] != 0 || payload[3] != 0 {
        return None;
    }
    let byte_off = (payload[0] as usize).checked_mul(4)?;
    let byte_len = (payload[1] as usize).checked_mul(8)?;
    let byte_end = byte_off.checked_add(byte_len)?;
    let slice = pool_bytes.get(byte_off..byte_end)?;
    LinearCurve::intern_ne_bytes(slice).map(EasingCurve::LinearStops)
}

#[inline]
pub(crate) fn validate_easing_words_pooled(
    tag: u32,
    payload: [u32; 4],
    validator: &mut LinearStopPoolValidator<'_>,
) -> bool {
    if tag == EASING_LINEAR_STOPS {
        validator.validate_payload(payload)
    } else {
        decode_non_linear_easing_words(tag, payload).is_some()
    }
}

#[inline]
pub(crate) fn encode_transition_words_pooled(
    t: &TransitionSpec,
    pool: &mut LinearStopPoolWriter,
) -> [u32; TRANSITION_STRIDE] {
    let (tag, payload) = encode_easing_words_pooled(t.easing, pool);
    let hdr = u32::from(t.property as u8) | (tag << 8) | (u32::from(t.reduced_motion_instant) << 16);
    [hdr, t.duration_ms.0, t.delay_ms.0, payload[0], payload[1], payload[2], payload[3]]
}

#[inline]
pub(crate) fn decode_transition_words_pooled(
    w: [u32; TRANSITION_STRIDE],
    pool: &[u32],
) -> Option<TransitionSpec> {
    let hdr = w[0];
    if ((hdr >> 16) & 0xFF) > 1 || (hdr >> 24) != 0 {
        return None;
    }
    let easing = decode_easing_words_pooled((hdr >> 8) & 0xFF, [w[3], w[4], w[5], w[6]], pool)?;
    Some(TransitionSpec {
        property: TransitionProperty::try_from_word(u32::from(hdr as u8))?,
        duration_ms: DurationMs(w[1]),
        delay_ms: DurationMs(w[2]),
        easing,
        reduced_motion_instant: ((hdr >> 16) & 0xFF) != 0,
    })
}

#[inline]
pub(crate) fn decode_transition_words_bytes_pooled(
    w: [u32; TRANSITION_STRIDE],
    pool_bytes: &[u8],
) -> Option<TransitionSpec> {
    let hdr = w[0];
    if ((hdr >> 16) & 0xFF) > 1 || (hdr >> 24) != 0 {
        return None;
    }
    let easing =
        decode_easing_words_bytes_pooled((hdr >> 8) & 0xFF, [w[3], w[4], w[5], w[6]], pool_bytes)?;
    Some(TransitionSpec {
        property: TransitionProperty::try_from_word(u32::from(hdr as u8))?,
        duration_ms: DurationMs(w[1]),
        delay_ms: DurationMs(w[2]),
        easing,
        reduced_motion_instant: ((hdr >> 16) & 0xFF) != 0,
    })
}

#[inline]
pub(crate) fn validate_transition_words_pooled(
    w: [u32; TRANSITION_STRIDE],
    validator: &mut LinearStopPoolValidator<'_>,
) -> bool {
    let hdr = w[0];
    TransitionProperty::try_from_word(u32::from(hdr as u8)).is_some()
        && ((hdr >> 16) & 0xFF) <= 1
        && (hdr >> 24) == 0
        && validate_easing_words_pooled((hdr >> 8) & 0xFF, [w[3], w[4], w[5], w[6]], validator)
}
