//! Internal signal bundles, callback containers, and zero-allocation catalog/key resolution
//! helpers shared between `engine::ops` and `controller`.

use core::ops::Range;

use nativeview_reactive::{Callback, LocalSignal, untrack};

use crate::anchor::{ReconcileTrigger, RevealPhase};
use crate::estimator::{ItemKey, ItemType};
use crate::layout::{ItemCatalog, ItemSpanProvider};
use crate::px::Px16Sum;
use crate::recycle::SlotId;
use crate::scroll_helpers::{EdgeEvents, ViewabilityEvent};
use crate::size_model::ItemLoadState;
use crate::sticky::StickyHeaderPlacement;

/// Monotonic non-zero scroll command sequence helper.
#[inline]
pub(crate) fn advance_scroll_seq(seq: u32) -> u32 {
    seq.wrapping_add(1).max(1)
}

/// Sanitizes an `f64` offset to finite non-negative logical pixels.
#[inline]
pub(crate) fn sanitize_nonneg_f64(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Pending item measurement state coalesced across an event batch (`Measurement` overrides
/// `TailGrow` so non-tail MVCP is preserved while `StickToEnd` stays active for both).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PendingMeasurement {
    pub trigger: ReconcileTrigger,
    pub now_ms: u64,
}

/// Visual spacer and total-extent snapshot consumed by `FlowSpacers`, `PositionedCanvas`,
/// and `Scroll::virtual_*` table effects.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SpacerSnapshot {
    pub leading_px: f32,
    pub trailing_px: f32,
    pub visual_total_px: f32,
    pub rendered_px: f32,
    pub align_end_px: f32,
}

/// Programmatic scroll command written to `Scroll::requested_scroll_{x,y,seq}`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScrollCommand {
    pub req_x: Option<f32>,
    pub req_y: Option<f32>,
    pub seq: u32,
}

/// Initial geometry snapshot read when a new keyed row or recycled slot mounts.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MountedItemInit {
    pub index: usize,
    pub key: ItemKey,
    pub item_type: ItemType,
    pub epoch: u64,
    pub active: bool,
    pub main_offset: f32,
    pub cross_offset: f32,
    pub cross_size: f32,
    pub fixed_main_size: Option<f32>,
    pub load_state: ItemLoadState,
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
    pub spacers: LocalSignal<SpacerSnapshot>,
    pub scroll_cmd: LocalSignal<ScrollCommand>,
    pub visible_keys: LocalSignal<Vec<ItemKey>>,
    pub slot_order: LocalSignal<Vec<SlotId>>,
    pub sticky_placements: LocalSignal<Vec<StickyHeaderPlacement>>,
    pub sticky_scroll_px16: LocalSignal<Px16Sum>,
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
