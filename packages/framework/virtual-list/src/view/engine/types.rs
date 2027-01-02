//! Internal signal bundles, callback containers, and zero-allocation catalog/key resolution
//! helpers shared between `engine::ops` and `controller`.

pub(crate) use crate::px::sanitize_nonneg_f64;
use core::ops::Range;

use nativeview_reactive::{Callback, FlatState, FlatStateOwned, LocalSignal, Signal, SlabData, untrack};

use crate::anchor::{AnchorSnapshot, ReconcileTrigger, RevealPhase};
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{Axis, InlineDirection, ItemCatalog, ItemSpanProvider};
use crate::px::{Px16, Px16Sum};
use crate::recycle::SlotId;
use crate::view::hold::PlacedSpan;
use crate::view::rendering::RowContent;
use crate::view::scroller::hear::RestTimer;
use crate::scroll_helpers::{EdgeEvents, ViewabilityEvent};
use crate::size_model::ItemLoadState;
use crate::sticky::StickyHeaderPlacement;

/// Monotonic non-zero scroll command sequence helper.
#[inline]
pub(crate) fn advance_scroll_seq(seq: u32) -> u32 {
    seq.wrapping_add(1).max(1)
}

/// Steps a controller's monotonic clock using host `now_ms` when non-zero, or advancing by 16 ms.
#[inline]
pub(crate) fn step_clock(synthetic_ms: &mut u64, now_ms: u64) -> u64 {
    if now_ms > 0 {
        *synthetic_ms = (*synthetic_ms).max(now_ms);
        now_ms
    } else {
        *synthetic_ms = synthetic_ms.saturating_add(16);
        *synthetic_ms
    }
}

/// Safety cap on speculative `ScrollEvent::Prepare` overscan expansion per side (in viewports)
/// so a malformed host rect (e.g. `height = 1e7`) can never OOM-mount unbounded items.
pub(crate) const MAX_PREPARED_VIEWPORTS: u64 = 4;

/// Duration (ms) after which an idle `ScrollEvent::Prepare` window expires so stale pre-mounted
/// rows/cells do not remain mounted indefinitely after scroll settles or on idle mount/hover.
pub(crate) const PREPARED_WINDOW_IDLE_TTL_MS: u64 = 500;

/// Speculative `ScrollEvent::Prepare` logical interval plus last-updated timestamp for idle TTL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PreparedWindow {
    pub range: Option<(Px16Sum, Px16Sum)>,
    pub updated_ms: u64,
}

impl PreparedWindow {
    #[inline]
    pub(crate) const fn is_some(&self) -> bool {
        self.range.is_some()
    }

    #[inline]
    pub(crate) fn clear(&mut self) -> bool {
        let had = self.range.is_some();
        self.range = None;
        self.updated_ms = 0;
        had
    }

    #[inline]
    pub(crate) fn set(&mut self, next: Option<(Px16Sum, Px16Sum)>, now_ms: u64, rest: &RestTimer) -> bool {
        if next.is_some() {
            rest.start();
        }
        let changed = self.range != next;
        self.range = next;
        self.updated_ms = if next.is_some() { now_ms } else { 0 };
        changed
    }

    #[inline]
    pub(crate) fn expire_if_idle(&mut self, idle: bool, now_ms: u64) -> bool {
        if idle
            && self.range.is_some()
            && now_ms.saturating_sub(self.updated_ms) >= PREPARED_WINDOW_IDLE_TTL_MS
        {
            self.clear();
            true
        } else {
            false
        }
    }
}

/// Extracts the non-negative main-axis visual interval `(start, end)` from a `ScrollEvent::Prepare`
/// content rect `(x, y, width, height)`. Returns `None` for non-finite or non-positive extents.
#[inline]
pub(crate) fn extract_prepare_main_visual_range(
    axis: Axis,
    direction: InlineDirection,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
) -> Option<(f64, f64)> {
    let (origin, extent) = match axis {
        Axis::Vertical => (f64::from(y), f64::from(height)),
        Axis::Horizontal => (f64::from(x), f64::from(width)),
    };
    if !origin.is_finite() || !extent.is_finite() || extent <= 0.0 {
        return None;
    }
    let (start, end) = if axis == Axis::Horizontal && direction == InlineDirection::Rtl {
        if origin < 0.0 {
            ((-(origin + extent)).max(0.0), (-origin).max(0.0))
        } else {
            (origin.max(0.0), (origin + extent).max(0.0))
        }
    } else {
        (origin.max(0.0), (origin + extent).max(0.0))
    };
    (end > start && start.is_finite() && end.is_finite()).then_some((start, end))
}

/// Expands `(ov_before, ov_after)` to cover the union of the viewport and `prepared`, clamped
/// to `±MAX_PREPARED_VIEWPORTS` viewports. Returns `(ov_before, ov_after, keep_prepared)`.
#[inline]
pub(crate) fn expand_overscan_with_prepared_window(
    logical_scroll: Px16Sum,
    viewport_main_px16: Px16,
    ov_before: Px16,
    ov_after: Px16,
    prepared: Option<(Px16Sum, Px16Sum)>,
    row_content: RowContent,
) -> (Px16, Px16, bool) {
    let Some((prep_start, prep_end)) = prepared else {
        return (ov_before, ov_after, false);
    };
    if viewport_main_px16.raw() == 0 {
        return (ov_before, ov_after, true);
    }
    let vp_main = Px16Sum::from_px16(viewport_main_px16);
    let vp_end = logical_scroll.saturating_add(vp_main);
    if row_content.may_wait() && (prep_end <= logical_scroll || prep_start >= vp_end) {
        // The scroll jumps past the rows between here and there. Waiting slots cover the new
        // place at once, so mounting those rows ahead only takes time from the ones that stay.
        return (ov_before, ov_after, true);
    }
    let max_extra_sum = Px16Sum(vp_main.raw().saturating_mul(MAX_PREPARED_VIEWPORTS));
    let keep_lo = logical_scroll.saturating_sub(max_extra_sum);
    let keep_hi = vp_end.saturating_add(max_extra_sum);
    if prep_end <= keep_lo || prep_start >= keep_hi {
        return (ov_before, ov_after, false);
    }
    let next_before = if prep_start < logical_scroll {
        ov_before.max(
            logical_scroll
                .saturating_sub(prep_start)
                .min(max_extra_sum)
                .saturating_to_px16(),
        )
    } else {
        ov_before
    };
    let next_after = if prep_end > vp_end {
        ov_after.max(
            prep_end
                .saturating_sub(vp_end)
                .min(max_extra_sum)
                .saturating_to_px16(),
        )
    } else {
        ov_after
    };
    (next_before, next_after, true)
}

/// Pending item measurement state coalesced across an event batch (`Measurement` overrides
/// `TailGrow` so non-tail MVCP is preserved while `StickToEnd` stays active for both).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PendingMeasurement {
    pub trigger: ReconcileTrigger,
    pub now_ms: u64,
    pub raw_now_ms: u64,
}

/// Visual spacer and total-extent snapshot consumed by `FlowSpacers`, `PositionedCanvas`,
/// and `Scroll::virtual_*` table effects.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SpacerSnapshot {
    pub leading_px: f32,
    pub trailing_px: f32,
    pub visual_total_px: f32,
}

/// Programmatic scroll command written to `Scroll::requested_scroll_{x,y,seq}`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScrollCommand {
    pub req_x: Option<f32>,
    pub req_y: Option<f32>,
    pub seq: u32,
}

pub(crate) use super::scroll_guard::{EmittedScrollGuard, EmittedScrollGuard2D};

/// Initial geometry snapshot read when a slot mounts.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MountedItemInit {
    pub index: usize,
    pub key: ItemKey,
    pub item_type: ItemType,
    pub epoch: u64,
    pub active: bool,
    pub main_offset: f32,
    pub cross_offset: f32,
    pub main_size: f32,
    pub cross_size: f32,
    pub fixed_main_size: Option<f32>,
    pub load_state: ItemLoadState,
}

/// Flat `StateSlab`-persisted semantic [`AnchorSnapshot`] for `VirtualList` restoration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PersistedAnchor {
    pub present: bool,
    pub key: u64,
    pub last_index: u64,
    pub edge_offset_px16: i64,
    pub anchor_end_edge: bool,
}

impl PersistedAnchor {
    pub const NONE: Self = Self {
        present: false,
        key: 0,
        last_index: 0,
        edge_offset_px16: 0,
        anchor_end_edge: false,
    };

    #[inline]
    pub const fn from_snapshot(snap: AnchorSnapshot) -> Self {
        Self {
            present: true,
            key: snap.key.raw(),
            last_index: snap.last_index as u64,
            edge_offset_px16: snap.edge_offset_px16,
            anchor_end_edge: snap.anchor_end_edge,
        }
    }

    #[inline]
    pub const fn to_snapshot(self) -> Option<AnchorSnapshot> {
        if !self.present {
            return None;
        }
        Some(AnchorSnapshot {
            key: ItemKey(self.key),
            last_index: self.last_index as usize,
            edge_offset_px16: self.edge_offset_px16,
            anchor_end_edge: self.anchor_end_edge,
        })
    }
}

impl FlatState for PersistedAnchor {
    const TYPE_TAG: u64 = nativeview_abi::xxh64(b"nv.vlist.persisted_anchor.v1", 0);
    type View<'a> = Self;

    fn write_to_slab(&self, words: &mut Vec<u32>, _bytes: &mut Vec<u8>) {
        self.encode_words(words);
    }

    fn view_from_slab<'a>(data: SlabData<'a>) -> Self::View<'a> {
        let Some(w) = data.as_words() else {
            return Self::NONE;
        };
        if w.len() != 7 {
            return Self::NONE;
        }
        Self::view_from_words(w).0
    }

    fn validate_slab_bytes(data: SlabData<'_>) -> bool {
        data.as_words().is_some_and(|w| w.len() == 7)
    }

    fn encode_words(&self, out: &mut Vec<u32>) {
        let flags = u32::from(self.present) | (u32::from(self.anchor_end_edge) << 1);
        out.push(flags);
        out.push(self.key as u32);
        out.push((self.key >> 32) as u32);
        out.push(self.last_index as u32);
        out.push((self.last_index >> 32) as u32);
        let edge_bits = self.edge_offset_px16 as u64;
        out.push(edge_bits as u32);
        out.push((edge_bits >> 32) as u32);
    }

    fn validate_words(words: &[u32]) -> Option<usize> {
        (words.len() >= 7).then_some(7)
    }

    fn view_from_words<'a>(words: &'a [u32]) -> (Self::View<'a>, usize) {
        (
            Self {
                present: (words[0] & 1) != 0,
                anchor_end_edge: (words[0] & 2) != 0,
                key: u64::from(words[1]) | (u64::from(words[2]) << 32),
                last_index: u64::from(words[3]) | (u64::from(words[4]) << 32),
                edge_offset_px16: (u64::from(words[5]) | (u64::from(words[6]) << 32)) as i64,
            },
            7,
        )
    }
}

impl FlatStateOwned for PersistedAnchor {
    fn from_slab(data: SlabData<'_>) -> Self {
        Self::view_from_slab(data)
    }

    fn decode_words(words: &[u32]) -> Option<(Self, usize)> {
        (words.len() >= 7).then(|| Self::view_from_words(words))
    }
}

/// Reactive signals owned by [`super::controller::VirtualListController`] and updated in one
/// `batch` per sync.
#[derive(Clone, Copy)]
pub(crate) struct ControllerSignals {
    pub visible_range: LocalSignal<Range<usize>>,
    pub scroll_offset: LocalSignal<f64>,
    pub is_at_end: LocalSignal<bool>,
    pub reveal_phase: LocalSignal<RevealPhase>,
    pub total_extent: LocalSignal<f64>,
    pub viewport_main: LocalSignal<f32>,
    pub viewport_cross: LocalSignal<f32>,
    pub active_columns: LocalSignal<usize>,
    pub item_count: LocalSignal<usize>,
    /// Monotonic counter incremented on structural dataset mutations (`prepend`, `append`,
    /// `insert_at`, `remove_at`, `set_count`, `replace_items`). Never written on steady-state
    /// scroll/resize/measurement ticks.
    pub mutation_epoch: LocalSignal<u64>,
    pub spacers: LocalSignal<SpacerSnapshot>,
    /// What the hold layer covers, for a view that has one.
    pub placed: Option<LocalSignal<PlacedSpan>>,
    pub scroll_cmd: LocalSignal<ScrollCommand>,
    pub slot_order: LocalSignal<Vec<SlotId>>,
    pub sticky_placements: LocalSignal<Vec<StickyHeaderPlacement>>,
    pub sticky_scroll_px16: LocalSignal<Px16Sum>,
    pub persisted_anchor: Signal<PersistedAnchor>,
}

/// Optional user callbacks wired from [`super::list::VirtualList`] into the controller.
#[derive(Clone, Copy, Default)]
pub(crate) struct ControllerCallbacks {
    pub get_key: Option<Callback<usize, ItemKey>>,
    pub get_item_type: Option<Callback<usize, ItemType>>,
    pub get_item_size: Option<Callback<usize, f32>>,
    pub get_load_state: Option<Callback<usize, ItemLoadState>>,
    pub get_col_span: Option<Callback<(usize, usize), usize>>,
    pub on_range_needed: Option<Callback<Range<usize>>>,
    pub on_start_reached: Option<Callback<()>>,
    pub on_end_reached: Option<Callback<()>>,
    pub on_viewable_items_changed: Option<Callback<Vec<ViewabilityEvent>>>,
}

/// Side-effect notifications deferred until after `StoredValue::with_mut` borrows release so user
/// callbacks may re-entrantly call controller methods without borrowing conflicts.
#[derive(Default)]
pub(crate) struct DeferredCallbacks {
    pub range_needed: Option<Range<usize>>,
    pub edge_events: EdgeEvents,
    pub viewable_events: Option<Vec<ViewabilityEvent>>,
    pub on_range_needed: Option<Callback<Range<usize>>>,
    pub on_start_reached: Option<Callback<()>>,
    pub on_end_reached: Option<Callback<()>>,
    pub on_viewable_items_changed: Option<Callback<Vec<ViewabilityEvent>>>,
}

impl DeferredCallbacks {
    pub(crate) fn flush(self) {
        if let Some(range) = self.range_needed
            && let Some(cb) = self.on_range_needed
        {
            let _ = cb.try_call(range);
        }
        if self.edge_events.start_reached
            && let Some(cb) = self.on_start_reached
        {
            let _ = cb.try_call(());
        }
        if self.edge_events.end_reached
            && let Some(cb) = self.on_end_reached
        {
            let _ = cb.try_call(());
        }
        if let Some(events) = self.viewable_events
            && !events.is_empty()
            && let Some(cb) = self.on_viewable_items_changed
        {
            let _ = cb.try_call(events);
        }
    }
}

/// Zero-allocation [`ItemCatalog`] reading optional reactive callbacks under `untrack`.
pub(crate) struct CallbackCatalog {
    pub len: usize,
    pub get_key: Option<Callback<usize, ItemKey>>,
    pub get_item_type: Option<Callback<usize, ItemType>>,
}

impl ItemCatalog for CallbackCatalog {
    #[inline(always)]
    fn len(&self) -> usize {
        self.len
    }

    #[inline]
    fn key(&self, index: usize) -> ItemKey {
        match self.get_key {
            Some(cb) => untrack(|| cb.try_call(index)).unwrap_or(ItemKey(index as u64)),
            None => ItemKey(index as u64),
        }
    }

    #[inline]
    fn item_type(&self, index: usize) -> ItemType {
        match self.get_item_type {
            Some(cb) => untrack(|| cb.try_call(index)).unwrap_or(ItemType::DEFAULT),
            None => ItemType::DEFAULT,
        }
    }
}

/// Zero-allocation [`ItemSpanProvider`] backed by an optional reactive callback `(index, cols) -> span`.
pub(crate) struct CallbackSpanProvider {
    pub cb: Callback<(usize, usize), usize>,
}

impl ItemSpanProvider for CallbackSpanProvider {
    #[inline]
    fn col_span(&self, index: usize, columns: usize) -> usize {
        untrack(|| self.cb.try_call((index, columns))).unwrap_or(1)
    }
}

/// Resolves `key` to a current index in `0..catalog.len()`, prioritizing O(1) hints before scan.
pub(crate) fn resolve_key_index(
    catalog: &CallbackCatalog,
    key: ItemKey,
    hint: usize,
    prepend_shift: usize,
) -> Option<usize> {
    let len = catalog.len();
    if len == 0 {
        return None;
    }
    if prepend_shift > 0 {
        let shifted = hint.saturating_add(prepend_shift);
        if shifted < len && catalog.key(shifted) == key {
            return Some(shifted);
        }
    }
    if hint < len && catalog.key(hint) == key {
        return Some(hint);
    }
    let lo = hint.saturating_sub(64);
    let hi = hint.saturating_add(65).min(len);
    for i in lo..hi {
        if catalog.key(i) == key {
            return Some(i);
        }
    }
    if catalog.get_key.is_none() {
        if prepend_shift > 0 {
            let shifted = hint.saturating_add(prepend_shift);
            if shifted < len {
                return Some(shifted);
            }
        }
        return usize::try_from(key.raw()).ok().filter(|&i| i < len);
    }
    for i in 0..lo {
        if catalog.key(i) == key {
            return Some(i);
        }
    }
    for i in hi..len {
        if catalog.key(i) == key {
            return Some(i);
        }
    }
    if prepend_shift > 0 {
        let shifted = hint.saturating_add(prepend_shift);
        if shifted < len {
            return Some(shifted);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_prepare_rtl_cases_and_continuity() {
        let rtl = |x: f32, w: f32| {
            extract_prepare_main_visual_range(Axis::Horizontal, InlineDirection::Rtl, x, 0.0, w, 100.0)
        };
        assert_eq!(rtl(-800.0, 800.0), Some((0.0, 800.0)));
        assert_eq!(rtl(-799.0, 800.0), Some((0.0, 799.0)));
        assert_eq!(rtl(-400.0, 800.0), Some((0.0, 400.0)));
        assert_eq!(rtl(0.0, 800.0), Some((0.0, 800.0)));
        assert_eq!(rtl(100.0, 800.0), Some((100.0, 900.0)));
        assert_eq!(rtl(-1000.0, 400.0), Some((600.0, 1000.0)));
        // Strict continuity across `origin + extent == 0` ([-805..=-795], extent=800).
        let mut prev = rtl(-805.0, 800.0).expect("range");
        for origin in -804..=-795 {
            let cur = rtl(origin as f32, 800.0).expect("range");
            assert!(
                (cur.0 - prev.0).abs() <= 1.0 && (cur.1 - prev.1).abs() <= 1.0,
                "discontinuous RTL prepare jump at origin={origin}: prev={prev:?} cur={cur:?}"
            );
            prev = cur;
        }
        // LTR and Vertical clip to [0, +∞) and reject non-positive / non-finite rects.
        assert_eq!(
            extract_prepare_main_visual_range(Axis::Vertical, InlineDirection::Ltr, 0.0, -50.0, 400.0, 200.0),
            Some((0.0, 150.0))
        );
        assert_eq!(
            extract_prepare_main_visual_range(Axis::Vertical, InlineDirection::Ltr, 0.0, -300.0, 400.0, 200.0),
            None
        );
        assert_eq!(rtl(f32::NAN, 400.0), None);
        assert_eq!(rtl(0.0, 0.0), None);
    }

    #[test]
    fn prepared_window_idle_ttl_expires_only_when_idle() {
        let mut pw = PreparedWindow::default();
        assert!(pw.set(Some((Px16Sum::ZERO, Px16Sum::from_px_u64(800))), 100, &RestTimer::default()));
        assert!(!pw.expire_if_idle(false, 10_000), "active scroll must not expire TTL");
        assert!(!pw.expire_if_idle(true, 100 + PREPARED_WINDOW_IDLE_TTL_MS - 1));
        assert!(pw.expire_if_idle(true, 100 + PREPARED_WINDOW_IDLE_TTL_MS));
        assert!(!pw.is_some());
    }
}
