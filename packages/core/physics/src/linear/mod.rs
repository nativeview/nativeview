//! CSS Easing Functions Level 2 `linear(...)` piecewise-linear timing curves
//! ([`LinearStop`], [`LinearCurve`], [`parse_css_linear_easing`]).
//!
//! Static stop slices (such as those emitted by `tw!("ease-[linear(...)]")`) live in `.rodata`
//! with zero heap allocations and zero lock acquisitions; runtime slices and decoded wire payloads
//! deduplicate through a bounded, leak-free `xxh64` LRU pool (`MAX_POOL_ENTRIES = 512`,
//! `MAX_POOL_STOPS = 32_768` = 256 KiB ceiling) so steady-state evaluation and repeat decode
//! allocate zero bytes.

mod parse;
#[cfg(test)]
mod tests;

use core::fmt;
use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use nativeview_hash::Xxh64Hasher;

use crate::finite_or;

pub use parse::{parse_css_linear_easing, LinearEasingParseError};

/// Maximum number of control points accepted in a single [`LinearCurve`] (CSS parser and wire
/// codec share this bound so untrusted payloads cannot force unbounded allocations).
pub const MAX_LINEAR_STOPS: usize = 1024;

/// Maximum number of distinct runtime-interned curves retained in the global pool.
pub const MAX_POOL_ENTRIES: usize = 512;

/// Maximum total [`LinearStop`]s retained across all runtime-interned curves (`32,768` stops =
/// `256 KiB`), preventing unbounded memory growth from live-reload churn or untrusted wire floods.
pub const MAX_POOL_STOPS: usize = 32_768;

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

#[derive(Clone, Copy)]
enum LinearCurveRepr {
    Static(&'static [LinearStop]),
    Pooled { slot: u16, generation: u32 },
}

/// Immutable `Copy` handle to a CSS Easing Functions Level 2 `linear(...)` stop table.
///
/// Constructed with zero allocations from `'static` slices ([`Self::from_static`]) or deduplicated
/// via a bounded `xxh64` LRU slot pool ([`Self::intern`], [`Self::intern_words`],
/// [`Self::intern_ne_bytes`], [`Self::parse_css`]) with zero leaked memory. Steady-state
/// [`Self::evaluate`] runs an `O(log N)` binary search with zero heap allocations.
#[derive(Clone, Copy)]
pub struct LinearCurve(LinearCurveRepr);

const IDENTITY_STOPS: [LinearStop; 2] = [LinearStop::new(0.0, 0.0), LinearStop::new(1.0, 1.0)];

const _: () = {
    assert!(core::mem::size_of::<LinearStop>() == 8);
    assert!(core::mem::size_of::<LinearCurve>() <= 16);
    assert!(core::mem::size_of::<crate::EasingCurve>() <= 24);
};

struct PoolEntry {
    stops: Box<[LinearStop]>,
    generation: u32,
    hash: u64,
    last_used: AtomicU64,
}

struct LinearPool {
    slots: Vec<Option<PoolEntry>>,
    by_hash: HashMap<u64, Vec<u16>>,
    occupied: usize,
    total_stops: usize,
    next_gen: u32,
    clock: AtomicU64,
}

impl Default for LinearPool {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            by_hash: HashMap::new(),
            occupied: 0,
            total_stops: 0,
            next_gen: 1,
            clock: AtomicU64::new(1),
        }
    }
}

impl LinearPool {
    #[inline]
    fn get_slice(&self, slot: u16, generation: u32) -> &[LinearStop] {
        let Some(entry) = self
            .slots
            .get(usize::from(slot))
            .and_then(Option::as_ref)
            .filter(|e| e.generation == generation)
        else {
            return &IDENTITY_STOPS;
        };
        let tick = self.clock.load(Ordering::Relaxed);
        if entry.last_used.load(Ordering::Relaxed) != tick {
            entry.last_used.store(tick, Ordering::Relaxed);
        }
        &entry.stops
    }

    #[inline]
    fn lookup(&self, hash: u64, matches: &impl Fn(&[LinearStop]) -> bool) -> Option<LinearCurve> {
        let indices = self.by_hash.get(&hash)?;
        for &slot in indices {
            if let Some(Some(entry)) = self.slots.get(usize::from(slot))
                && matches(&entry.stops)
            {
                let tick = self.clock.fetch_add(1, Ordering::Relaxed);
                entry.last_used.store(tick, Ordering::Relaxed);
                return Some(LinearCurve(LinearCurveRepr::Pooled {
                    slot,
                    generation: entry.generation,
                }));
            }
        }
        None
    }

    fn evict_lru(&mut self) {
        let mut victim: Option<(usize, u64)> = None;
        for (idx, slot) in self.slots.iter().enumerate() {
            if let Some(entry) = slot {
                let ts = entry.last_used.load(Ordering::Relaxed);
                if victim.is_none_or(|(_, best)| ts < best) {
                    victim = Some((idx, ts));
                }
            }
        }
        let Some((idx, _)) = victim else {
            return;
        };
        if let Some(old) = self.slots[idx].take() {
            self.occupied = self.occupied.saturating_sub(1);
            self.total_stops = self.total_stops.saturating_sub(old.stops.len());
            let slot_u16 = idx as u16;
            if let Some(bucket) = self.by_hash.get_mut(&old.hash) {
                bucket.retain(|&s| s != slot_u16);
                if bucket.is_empty() {
                    self.by_hash.remove(&old.hash);
                }
            }
        }
    }

    fn insert(&mut self, hash: u64, stops: Box<[LinearStop]>) -> LinearCurve {
        let new_len = stops.len();
        while (self.occupied >= MAX_POOL_ENTRIES || self.total_stops + new_len > MAX_POOL_STOPS)
            && self.occupied > 0
        {
            self.evict_lru();
        }
        let slot_idx = if let Some(free) = self.slots.iter().position(Option::is_none) {
            free
        } else {
            let idx = self.slots.len();
            self.slots.push(None);
            idx
        };
        let generation = self.next_gen;
        self.next_gen = self.next_gen.wrapping_add(1).max(1);
        let tick = self.clock.fetch_add(1, Ordering::Relaxed);
        self.slots[slot_idx] = Some(PoolEntry {
            stops,
            generation,
            hash,
            last_used: AtomicU64::new(tick),
        });
        self.occupied += 1;
        self.total_stops += new_len;
        let slot_u16 = slot_idx as u16;
        self.by_hash.entry(hash).or_default().push(slot_u16);
        LinearCurve(LinearCurveRepr::Pooled { slot: slot_u16, generation })
    }
}

static LINEAR_POOL: OnceLock<RwLock<LinearPool>> = OnceLock::new();

#[inline]
fn pool() -> &'static RwLock<LinearPool> {
    LINEAR_POOL.get_or_init(|| RwLock::new(LinearPool::default()))
}

#[cfg(test)]
pub(crate) fn pool_stats() -> (usize, usize, usize) {
    let guard = pool().read().unwrap_or_else(|e| e.into_inner());
    let bucket_refs: usize = guard.by_hash.values().map(Vec::len).sum();
    (guard.occupied, guard.total_stops, bucket_refs)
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

/// Shared zero-allocation read-lock fast path + double-checked bounded write-lock interner for
/// slices, flat `u32` word pairs, and native-endian byte streams.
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
        if let Some(found) = guard.lookup(hash, &matches) {
            return found;
        }
    }
    let mut guard = pool().write().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = guard.lookup(hash, &matches) {
        return found;
    }
    guard.insert(hash, materialize().into_boxed_slice())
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
    pub const IDENTITY: Self = Self(LinearCurveRepr::Static(&IDENTITY_STOPS));

    /// Wraps a `'static` slice of [`LinearStop`]s with zero heap allocations and zero locks.
    ///
    /// Prefer canonical slices (at least 2 finite stops with non-decreasing `input`), such as
    /// those generated by `tw!("ease-[linear(...)]")`; malformed slices are normalized on
    /// [`Self::sanitized`] and guarded safely in [`Self::evaluate`].
    #[inline]
    pub const fn from_static(stops: &'static [LinearStop]) -> Self {
        Self(LinearCurveRepr::Static(stops))
    }

    /// Interns `stops` into the bounded content-addressed `xxh64` LRU pool, normalizing malformed
    /// slices (`< 2` stops, non-finite values, non-monotonic inputs, or `> MAX_LINEAR_STOPS`).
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
    /// stop list into the bounded pool.
    pub fn parse_css(raw: &str) -> Result<Self, LinearEasingParseError> {
        let stops = parse_css_linear_easing(raw)?;
        Ok(Self::intern(&stops))
    }

    /// Returns the `'static` stop slice when this handle was created by [`Self::from_static`], or
    /// `None` when backed by the bounded runtime pool (use [`Self::with_stops`] to inspect either).
    #[inline]
    pub const fn static_stops(self) -> Option<&'static [LinearStop]> {
        match self.0 {
            LinearCurveRepr::Static(s) => Some(s),
            LinearCurveRepr::Pooled { .. } => None,
        }
    }

    /// Invokes `f` with the underlying stop slice (zero allocations; zero locks for static curves).
    ///
    /// # Deadlocks
    ///
    /// For runtime-interned curves, this method holds a shared read guard on the process-global
    /// pool `RwLock` for the duration of `f`. Do **not** call other [`LinearCurve`] methods that
    /// re-acquire the pool lock (such as [`Self::intern`], [`Self::with_stops`],
    /// [`Self::evaluate`], or [`Self::segment_limits`]) from inside `f`, as re-entrant read
    /// locking can deadlock on writer-preferring OS `RwLock` implementations when another thread
    /// waits to intern a curve. Use [`Self::segment_limits_of`] on the borrowed slice or copy the
    /// needed data out first.
    #[inline]
    pub fn with_stops<R>(self, f: impl FnOnce(&[LinearStop]) -> R) -> R {
        match self.0 {
            LinearCurveRepr::Static(s) => f(s),
            LinearCurveRepr::Pooled { slot, generation } => {
                let guard = pool().read().unwrap_or_else(|e| e.into_inner());
                f(guard.get_slice(slot, generation))
            }
        }
    }

    /// Number of stops in this curve.
    #[inline]
    pub fn len(self) -> usize {
        self.with_stops(<[LinearStop]>::len)
    }

    /// Returns `true` when the stop slice is empty.
    #[inline]
    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// Returns `true` when the curve holds `2..=MAX_LINEAR_STOPS` finite, monotonic stops.
    #[inline]
    pub fn is_valid(self) -> bool {
        self.with_stops(is_valid_stops)
    }

    /// Returns a canonicalized [`LinearCurve`] (zero allocations and zero locks when already
    /// canonical).
    #[inline]
    pub fn sanitized(self) -> Self {
        match self.0 {
            LinearCurveRepr::Static(s) if is_canonical_stops(s) => self,
            LinearCurveRepr::Static(s) => Self::intern(s),
            LinearCurveRepr::Pooled { .. } => self,
        }
    }

    /// Evaluates the curve at `t` per CSS Easing Functions Level 2 §2.2.3 (`O(log N)` binary
    /// search, zero heap allocations).
    ///
    /// Preserves non-`0`/`1` endpoints, overshoot/undershoot, flat plateaus, duplicate-input
    /// vertical jumps (returning the last matching stop at exact input ties), and linear
    /// extrapolation outside `[first.input, last.input]`. Non-finite `t` yields `0.0`.
    #[inline]
    pub fn evaluate(self, t: f32) -> f32 {
        self.with_stops(|stops| evaluate_stops(stops, t))
    }

    /// Returns `(lim_{p -> lo+} evaluate(p), lim_{p -> hi-} evaluate(p))` across an open interval
    /// `(lo, hi)` that contains no interior stop inputs.
    ///
    /// Used by piecewise-linear compilers (such as WAAPI keyframe synthesis) to represent exact
    /// stop knots, plateaus, extrapolated ends, and duplicate-input vertical jumps.
    pub fn segment_limits(self, lo: f32, hi: f32) -> (f32, f32) {
        self.with_stops(|stops| segment_limits_stops(stops, lo, hi))
    }

    /// Slice-level companion to [`Self::segment_limits`] for callers already holding a stop slice
    /// inside [`Self::with_stops`] (avoids re-acquiring the pool lock).
    #[inline]
    pub fn segment_limits_of(stops: &[LinearStop], lo: f32, hi: f32) -> (f32, f32) {
        segment_limits_stops(stops, lo, hi)
    }
}

impl PartialEq for LinearCurve {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (self.0, other.0) {
            (LinearCurveRepr::Static(a), LinearCurveRepr::Static(b)) => a == b,
            (LinearCurveRepr::Static(a), LinearCurveRepr::Pooled { slot, generation }) => {
                let guard = pool().read().unwrap_or_else(|e| e.into_inner());
                a == guard.get_slice(slot, generation)
            }
            (LinearCurveRepr::Pooled { slot, generation }, LinearCurveRepr::Static(b)) => {
                let guard = pool().read().unwrap_or_else(|e| e.into_inner());
                guard.get_slice(slot, generation) == b
            }
            (
                LinearCurveRepr::Pooled { slot: s1, generation: g1 },
                LinearCurveRepr::Pooled { slot: s2, generation: g2 },
            ) => {
                if s1 == s2 && g1 == g2 {
                    return true;
                }
                let guard = pool().read().unwrap_or_else(|e| e.into_inner());
                guard.get_slice(s1, g1) == guard.get_slice(s2, g2)
            }
        }
    }
}

impl fmt::Debug for LinearCurve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.with_stops(|s| f.debug_tuple("LinearCurve").field(&s).finish())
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

fn segment_limits_stops(stops: &[LinearStop], lo: f32, hi: f32) -> (f32, f32) {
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
