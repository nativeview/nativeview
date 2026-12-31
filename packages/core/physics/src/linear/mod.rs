//! CSS Easing Functions Level 2 `linear(...)` piecewise-linear timing curves
//! ([`LinearStop`], [`LinearCurve`], [`parse_css_linear_easing`]).
//!
//! Static stop slices (such as those emitted by `tw!("ease-[linear(...)]")`) live in `.rodata`
//! with zero heap allocations and zero lock acquisitions; runtime slices and decoded wire payloads
//! deduplicate through a content-addressed `xxh64` pool so steady-state evaluation and repeat
//! decode allocate zero bytes.

mod parse;
#[cfg(test)]
mod tests;

use core::fmt;
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use nativeview_hash::Xxh64Hasher;

use crate::finite_or;

pub use parse::{parse_css_linear_easing, LinearEasingParseError};

/// Maximum number of control points accepted in a single [`LinearCurve`] (CSS parser and wire
/// codec share this bound so untrusted payloads cannot force unbounded allocations).
pub const MAX_LINEAR_STOPS: usize = 1024;

/// One `(input, output)` control point in a CSS Easing Functions Level 2 `linear(...)` curve.
///
/// `input` is normalized input progress (`75%` → `0.75`; values `< 0.0` or `> 1.0` are valid per
/// CSS Easing Level 2), and `output` is the eased output progress (unbounded; values `< 0.0` or
/// `> 1.0` express anticipation and overshoot).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinearStop {
    /// Input progress position along the curve.
    pub input: f32,
    /// Output progress value at [`Self::input`].
    pub output: f32,
}

impl LinearStop {
    /// Creates a [`LinearStop`] at `(input, output)`.
    #[inline]
    pub const fn new(input: f32, output: f32) -> Self {
        Self { input, output }
    }
}

/// Immutable `Copy` handle to a CSS Easing Functions Level 2 `linear(...)` stop table.
///
/// Constructed with zero allocations from `'static` slices ([`Self::from_static`]) or deduplicated
/// via an `xxh64` content-addressed pool ([`Self::intern`], [`Self::intern_words`],
/// [`Self::parse_css`]). Steady-state [`Self::evaluate`] runs an `O(log N)` binary search with
/// zero locks and zero heap allocations.
#[derive(Clone, Copy)]
pub struct LinearCurve(&'static [LinearStop]);

const IDENTITY_STOPS: [LinearStop; 2] = [LinearStop::new(0.0, 0.0), LinearStop::new(1.0, 1.0)];

const _: () = {
    assert!(core::mem::size_of::<LinearStop>() == 8);
    assert!(core::mem::size_of::<LinearCurve>() <= 16);
    assert!(core::mem::size_of::<crate::EasingCurve>() <= 24);
};

#[derive(Default)]
struct LinearPool {
    entries: Vec<&'static [LinearStop]>,
    by_hash: HashMap<u64, Vec<usize>>,
}

static LINEAR_POOL: OnceLock<RwLock<LinearPool>> = OnceLock::new();

#[inline]
fn pool() -> &'static RwLock<LinearPool> {
    LINEAR_POOL.get_or_init(|| RwLock::new(LinearPool::default()))
}

#[inline]
pub(super) fn normalize_zero(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

#[inline]
fn canon_f32(v: f32) -> f32 {
    if !v.is_finite() || v == 0.0 { 0.0 } else { v }
}

#[inline]
fn canon_bits(v: f32) -> u32 {
    canon_f32(v).to_bits()
}

#[inline]
fn is_valid_stops(stops: &[LinearStop]) -> bool {
    if !(2..=MAX_LINEAR_STOPS).contains(&stops.len()) {
        return false;
    }
    let mut prev = f32::NEG_INFINITY;
    for s in stops {
        if !s.input.is_finite() || !s.output.is_finite() || s.input < prev {
            return false;
        }
        prev = s.input;
    }
    true
}

#[inline]
fn is_canonical_stops(stops: &[LinearStop]) -> bool {
    is_valid_stops(stops)
        && stops.iter().all(|s| {
            s.input.to_bits() == canon_bits(s.input) && s.output.to_bits() == canon_bits(s.output)
        })
}

/// Shared zero-allocation read-lock fast path + double-checked write-lock interner for slices,
/// flat `u32` word pairs, and native-endian byte streams.
fn intern_with(
    hash: u64,
    matches: impl Fn(&[LinearStop]) -> bool,
    materialize: impl FnOnce() -> Vec<LinearStop>,
) -> LinearCurve {
    if matches(&IDENTITY_STOPS) {
        return LinearCurve::IDENTITY;
    }
    {
        let guard = pool().read().unwrap_or_else(|e| e.into_inner());
        if let Some(indices) = guard.by_hash.get(&hash) {
            for &idx in indices {
                if let Some(&entry) = guard.entries.get(idx)
                    && matches(entry)
                {
                    return LinearCurve(entry);
                }
            }
        }
    }
    let mut guard = pool().write().unwrap_or_else(|e| e.into_inner());
    if let Some(indices) = guard.by_hash.get(&hash) {
        for &idx in indices {
            if let Some(&entry) = guard.entries.get(idx)
                && matches(entry)
            {
                return LinearCurve(entry);
            }
        }
    }
    let leaked: &'static [LinearStop] = Box::leak(materialize().into_boxed_slice());
    let idx = guard.entries.len();
    guard.entries.push(leaked);
    guard.by_hash.entry(hash).or_default().push(idx);
    LinearCurve(leaked)
}

fn intern_valid_slice(stops: &[LinearStop]) -> LinearCurve {
    let mut h = Xxh64Hasher::new(0);
    h.update_u64(stops.len() as u64);
    for s in stops {
        h.update_f32(s.input);
        h.update_f32(s.output);
    }
    intern_with(
        h.digest(),
        |entry| {
            entry.len() == stops.len()
                && entry.iter().zip(stops).all(|(a, b)| {
                    canon_bits(a.input) == canon_bits(b.input)
                        && canon_bits(a.output) == canon_bits(b.output)
                })
        },
        || {
            stops
                .iter()
                .map(|s| LinearStop::new(canon_f32(s.input), canon_f32(s.output)))
                .collect()
        },
    )
}

impl LinearCurve {
    /// Identity linear curve `linear(0 0%, 1 100%)`.
    pub const IDENTITY: Self = Self(&IDENTITY_STOPS);

    /// Wraps a `'static` slice of [`LinearStop`]s with zero heap allocations and zero locks.
    ///
    /// Prefer canonical slices (at least 2 finite stops with non-decreasing `input`), such as
    /// those generated by `tw!("ease-[linear(...)]")`; malformed slices are normalized on
    /// [`Self::sanitized`] and guarded safely in [`Self::evaluate`].
    #[inline]
    pub const fn from_static(stops: &'static [LinearStop]) -> Self {
        Self(stops)
    }

    /// Interns `stops` into the content-addressed `xxh64` pool, normalizing malformed slices
    /// (`< 2` stops, non-finite values, non-monotonic inputs, or `> MAX_LINEAR_STOPS`).
    ///
    /// Repeat calls with an already-interned valid slice perform zero heap allocations.
    pub fn intern(stops: &[LinearStop]) -> Self {
        if stops.is_empty() {
            return Self::IDENTITY;
        }
        if stops.len() == 1 {
            let y = canon_f32(stops[0].output);
            let pair = [LinearStop::new(0.0, y), LinearStop::new(1.0, y)];
            return intern_valid_slice(&pair);
        }
        if is_valid_stops(stops) {
            return intern_valid_slice(stops);
        }
        let len = stops.len().min(MAX_LINEAR_STOPS);
        let mut norm = Vec::with_capacity(len);
        let mut prev = f32::NEG_INFINITY;
        for s in &stops[..len] {
            let input = canon_f32(s.input).max(prev);
            prev = input;
            norm.push(LinearStop::new(input, canon_f32(s.output)));
        }
        intern_valid_slice(&norm)
    }

    /// Validates and interns packed `[input_bits, output_bits]` `u32` word pairs from a flat wire
    /// payload. Returns `None` if malformed; performs zero heap allocations on repeat decodes.
    pub fn intern_words(stop_words: &[u32]) -> Option<Self> {
        let count = stop_words.len() / 2;
        if !(2..=MAX_LINEAR_STOPS).contains(&count) || !stop_words.len().is_multiple_of(2) {
            return None;
        }
        let mut h = Xxh64Hasher::new(0);
        h.update_u64(count as u64);
        let mut prev = f32::NEG_INFINITY;
        for &[ib, ob] in stop_words.as_chunks::<2>().0 {
            let (input, output) = (f32::from_bits(ib), f32::from_bits(ob));
            if !input.is_finite() || !output.is_finite() || input < prev {
                return None;
            }
            prev = input;
            h.update_f32(input);
            h.update_f32(output);
        }
        Some(intern_with(
            h.digest(),
            |entry| {
                entry.len() == count
                    && entry
                        .iter()
                        .zip(stop_words.as_chunks::<2>().0)
                        .all(|(s, &[ib, ob])| {
                            canon_bits(s.input) == canon_bits(f32::from_bits(ib))
                                && canon_bits(s.output) == canon_bits(f32::from_bits(ob))
                        })
            },
            || {
                stop_words
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&[ib, ob]| {
                        LinearStop::new(
                            canon_f32(f32::from_bits(ib)),
                            canon_f32(f32::from_bits(ob)),
                        )
                    })
                    .collect()
            },
        ))
    }

    /// Validates and interns native-endian `[input_f32, output_f32]` pairs directly from raw bytes
    /// without alignment assumptions. Zero heap allocations on repeat decodes.
    pub fn intern_ne_bytes(stop_bytes: &[u8]) -> Option<Self> {
        let count = stop_bytes.len() / 8;
        if !(2..=MAX_LINEAR_STOPS).contains(&count) || !stop_bytes.len().is_multiple_of(8) {
            return None;
        }
        let read_pair = |c: &[u8; 8]| {
            (
                f32::from_ne_bytes([c[0], c[1], c[2], c[3]]),
                f32::from_ne_bytes([c[4], c[5], c[6], c[7]]),
            )
        };
        let mut h = Xxh64Hasher::new(0);
        h.update_u64(count as u64);
        let mut prev = f32::NEG_INFINITY;
        for chunk in stop_bytes.as_chunks::<8>().0 {
            let (input, output) = read_pair(chunk);
            if !input.is_finite() || !output.is_finite() || input < prev {
                return None;
            }
            prev = input;
            h.update_f32(input);
            h.update_f32(output);
        }
        Some(intern_with(
            h.digest(),
            |entry| {
                entry.len() == count
                    && entry
                        .iter()
                        .zip(stop_bytes.as_chunks::<8>().0)
                        .all(|(s, chunk)| {
                            let (input, output) = read_pair(chunk);
                            canon_bits(s.input) == canon_bits(input)
                                && canon_bits(s.output) == canon_bits(output)
                        })
            },
            || {
                stop_bytes
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|chunk| {
                        let (input, output) = read_pair(chunk);
                        LinearStop::new(canon_f32(input), canon_f32(output))
                    })
                    .collect()
            },
        ))
    }

    /// Parses a CSS Easing Functions Level 2 `linear(...)` string and interns the canonicalized
    /// stop list into the deduplicated pool.
    pub fn parse_css(raw: &str) -> Result<Self, LinearEasingParseError> {
        let stops = parse_css_linear_easing(raw)?;
        Ok(Self::intern(&stops))
    }

    /// Borrows the underlying stop slice (zero allocations, zero locks).
    #[inline]
    pub const fn stops(self) -> &'static [LinearStop] {
        self.0
    }

    /// Invokes `f` with the underlying stop slice (zero allocations, zero locks).
    #[inline]
    pub fn with_stops<R>(self, f: impl FnOnce(&[LinearStop]) -> R) -> R {
        f(self.0)
    }

    /// Number of stops in this curve.
    #[inline]
    pub const fn len(self) -> usize {
        self.0.len()
    }

    /// Returns `true` when the stop slice is empty.
    #[inline]
    pub const fn is_empty(self) -> bool {
        self.0.is_empty()
    }

    /// Returns `true` when the curve holds `2..=MAX_LINEAR_STOPS` finite, monotonic stops.
    #[inline]
    pub fn is_valid(self) -> bool {
        is_valid_stops(self.0)
    }

    /// Returns a canonicalized [`LinearCurve`] (zero allocations and zero locks when already
    /// canonical).
    #[inline]
    pub fn sanitized(self) -> Self {
        if is_canonical_stops(self.0) { self } else { Self::intern(self.0) }
    }

    /// Evaluates the curve at `t` per CSS Easing Functions Level 2 §2.2.3 (`O(log N)` binary
    /// search, zero heap allocations, zero locks).
    ///
    /// Preserves non-`0`/`1` endpoints, overshoot/undershoot, flat plateaus, duplicate-input
    /// vertical jumps (returning the last matching stop at exact input ties), and linear
    /// extrapolation outside `[first.input, last.input]`. Non-finite `t` yields `0.0`.
    #[inline]
    pub fn evaluate(self, t: f32) -> f32 {
        evaluate_stops(self.0, t)
    }

    /// Returns `(lim_{p -> lo+} evaluate(p), lim_{p -> hi-} evaluate(p))` across an open interval
    /// `(lo, hi)` that contains no interior stop inputs.
    ///
    /// Used by piecewise-linear compilers (such as WAAPI keyframe synthesis) to represent exact
    /// stop knots, plateaus, extrapolated ends, and duplicate-input vertical jumps.
    pub fn segment_limits(self, lo: f32, hi: f32) -> (f32, f32) {
        let stops = self.0;
        let n = stops.len();
        if n == 0 {
            return (normalize_zero(finite_or(lo, 0.0)), normalize_zero(finite_or(hi, 0.0)));
        }
        if n == 1 {
            let y = normalize_zero(finite_or(stops[0].output, 0.0));
            return (y, y);
        }
        let mid = 0.5 * (f64::from(finite_or(lo, 0.0)) + f64::from(finite_or(hi, 0.0)));
        let upper = stops.partition_point(|s| f64::from(finite_or(s.input, 0.0)) <= mid);
        let (a, b) = if upper == 0 {
            (stops[0], stops[1])
        } else if upper == n {
            (stops[n - 2], stops[n - 1])
        } else {
            (stops[upper - 1], stops[upper])
        };
        (evaluate_pair(a, b, lo), evaluate_pair(a, b, hi))
    }
}

impl PartialEq for LinearCurve {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        (core::ptr::eq(self.0.as_ptr(), other.0.as_ptr()) && self.0.len() == other.0.len())
            || self.0 == other.0
    }
}

impl fmt::Debug for LinearCurve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("LinearCurve").field(&self.0).finish()
    }
}

#[inline]
fn finite_linear_y(y_f64: f64) -> f32 {
    let y = y_f64 as f32;
    if y.is_finite() {
        normalize_zero(y)
    } else if y_f64.is_finite() {
        y_f64.signum() as f32 * f32::MAX
    } else {
        0.0
    }
}

#[inline]
fn evaluate_pair(a: LinearStop, b: LinearStop, t: f32) -> f32 {
    let ax = f64::from(finite_or(a.input, 0.0));
    let ay = f64::from(finite_or(a.output, 0.0));
    let bx = f64::from(finite_or(b.input, 0.0));
    let by = f64::from(finite_or(b.output, 0.0));
    if ax == bx {
        return normalize_zero(by as f32);
    }
    let frac = (f64::from(t) - ax) / (bx - ax);
    finite_linear_y(ay + (by - ay) * frac)
}

fn evaluate_stops(stops: &[LinearStop], t: f32) -> f32 {
    if !t.is_finite() {
        return 0.0;
    }
    let n = stops.len();
    if n == 0 {
        return normalize_zero(t);
    }
    if n == 1 {
        return normalize_zero(finite_or(stops[0].output, 0.0));
    }
    let upper = stops.partition_point(|s| finite_or(s.input, 0.0) <= t);
    if upper == 0 {
        return evaluate_pair(stops[0], stops[1], t);
    }
    if finite_or(stops[upper - 1].input, 0.0) == t {
        return normalize_zero(finite_or(stops[upper - 1].output, 0.0));
    }
    if upper == n {
        return evaluate_pair(stops[n - 2], stops[n - 1], t);
    }
    evaluate_pair(stops[upper - 1], stops[upper], t)
}
