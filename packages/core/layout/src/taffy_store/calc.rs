//! Zero-alloc `CalcTable` evaluation and Taffy `0.17.0` `CalcHandle` bridge for [`super::LayoutView`].
//!
//! Key invariants:
//! - Percentage-free `calc()` expressions (e.g. `calc(100vw - 32px)`) are folded directly into
//!   `Dimension::length(px)` / `LengthPercentageAuto::length(px)` / `LengthPercentage::length(px)`
//!   inside [`super::style::StyleView`] so Taffy never treats them as percentage-dependent (`auto`
//!   under indefinite parents).
//! - Percentage-containing expressions register a compact [`CalcEntry`] (carrying the winning
//!   `CalcTable` [`ResourceId`], `slot`, and the exact [`StyleView::cq_basis`] captured at
//!   style-read time — sound even for hoisted OOF boxes!) in the per-pass reusable [`CalcScratch`]
//!   arena and return `CalcHandle::from_bits(((idx as u64) + 1) << 3)` (always non-zero and
//!   8-byte aligned).
//! - Steady-state warm passes allocate 0 bytes: [`CalcScratch::clear`] retains capacity across frames.

use std::cell::RefCell;

use nativeview_store::{ContainerUnit, Length, NodeStore, ResourceId};
use nativeview_tables::media::MediaEnv;
use nativeview_tables::tables::{CalcEvalEnv, CalcExprView, CalcTable};
use taffy::style::{CalcHandle, Dimension, LengthPercentage, LengthPercentageAuto};
use taffy::util::{MaybeMath, MaybeResolve};

use super::subgrid::SendCompact;

/// Compact `Copy` record resolved by [`CalcContext::resolve_handle`].
#[derive(Debug, Clone, Copy, PartialEq)]
enum CalcEntry {
    /// Keyed `CalcTable` RPN program.
    Table {
        table_res: ResourceId,
        slot: u16,
        cq_w_bits: u32,
        cq_h_bits: u32,
    },
    /// Two-operand `min(a, b)` or `max(a, b)` grid track function combining `%` with lengths.
    TrackPair {
        is_max: bool,
        a_raw: u32,
        b_raw: u32,
        cq_w_bits: u32,
        cq_h_bits: u32,
    },
    /// A size with its limits, for a percentage that only Taffy knows the basis of.
    Clamp {
        size: SendCompact,
        min: SendCompact,
        max: SendCompact,
        floor: f32,
    },
}

/// Reusable per-pass scratch table mapping Taffy [`CalcHandle`]s back to `(CalcTable, slot, cq_basis)`.
#[derive(Debug, Default)]
pub(in crate::taffy_store) struct CalcScratch {
    entries: Vec<CalcEntry>,
}

impl CalcScratch {
    /// Empties entries while retaining allocated capacity for subsequent passes (0 allocs warm).
    #[inline]
    pub(in crate::taffy_store) fn clear(&mut self) {
        self.entries.clear();
    }

    /// Empties entries and releases heap capacity (called by `TaffyStoreLayout::reset`).
    #[inline]
    pub(in crate::taffy_store) fn reset(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }

    /// Registers an entry with recent-window deduplication and returns a non-zero, 8-byte-aligned
    /// [`CalcHandle`].
    #[inline]
    fn register_entry(&mut self, entry: CalcEntry) -> CalcHandle {
        // Fast dedup across recent entries prevents repeated style reads in one pass from growing
        // the scratch buffer unnecessarily.
        let scan_start = self.entries.len().saturating_sub(16);
        for (offset, existing) in self.entries[scan_start..].iter().enumerate() {
            if *existing == entry {
                return handle_from_index(scan_start + offset);
            }
        }
        let idx = self.entries.len();
        self.entries.push(entry);
        handle_from_index(idx)
    }

    /// Registers `(table_res, slot, cq_basis)` and returns a non-zero, 8-byte-aligned [`CalcHandle`].
    #[inline]
    fn register(&mut self, table_res: ResourceId, slot: u16, cq_basis: (f32, f32)) -> CalcHandle {
        self.register_entry(CalcEntry::Table {
            table_res,
            slot,
            cq_w_bits: cq_basis.0.to_bits(),
            cq_h_bits: cq_basis.1.to_bits(),
        })
    }

    /// Registers a percentage-dependent `min(a, b)` / `max(a, b)` grid track function.
    #[inline]
    fn register_track_pair(
        &mut self,
        is_max: bool,
        a: Length,
        b: Length,
        cq_basis: (f32, f32),
    ) -> CalcHandle {
        self.register_entry(CalcEntry::TrackPair {
            is_max,
            a_raw: a.0,
            b_raw: b.0,
            cq_w_bits: cq_basis.0.to_bits(),
            cq_h_bits: cq_basis.1.to_bits(),
        })
    }
}

#[inline(always)]
fn handle_from_index(idx: usize) -> CalcHandle {
    // Non-zero and 8-byte aligned (low 3 bits = 000) for Taffy's tagged CompactLength encoding.
    CalcHandle::from_bits(((idx as u64) + 1) << 3)
}

#[inline(always)]
fn index_from_handle(handle: CalcHandle) -> Option<usize> {
    let bits = handle.to_bits();
    if bits < 8 || (bits & 0x7) != 0 {
        return None;
    }
    usize::try_from((bits >> 3) - 1).ok()
}

/// Borrowed viewport/environment + scratch context carried by `LayoutView` and referenced (8 B)
/// from [`super::style::StyleView`].
#[derive(Clone, Copy)]
pub(in crate::taffy_store) struct CalcContext<'a> {
    pub(crate) vw: f32,
    pub(crate) vh: f32,
    pub(crate) dvh: f32,
    pub(crate) svh: f32,
    pub(crate) lvh: f32,
    pub(crate) safe_top: f32,
    pub(crate) safe_right: f32,
    pub(crate) safe_bottom: f32,
    pub(crate) safe_left: f32,
    pub(crate) kb_bottom: f32,
    pub(crate) scratch: &'a RefCell<CalcScratch>,
}

impl<'a> CalcContext<'a> {
    #[inline]
    pub(in crate::taffy_store) fn new(
        viewport: (f32, f32),
        media: &MediaEnv,
        scratch: &'a RefCell<CalcScratch>,
    ) -> Self {
        let vw = if viewport.0.is_finite() && viewport.0 > 0.0 { viewport.0 } else { 0.0 };
        let vh = if viewport.1.is_finite() && viewport.1 > 0.0 { viewport.1 } else { 0.0 };
        let fallback_h = |explicit: f32| {
            if explicit.is_finite() && explicit > 0.0 { explicit } else { vh }
        };
        let finite_non_neg = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        Self {
            vw,
            vh,
            dvh: fallback_h(media.dvh_px),
            svh: fallback_h(media.svh_px),
            lvh: fallback_h(media.lvh_px),
            safe_top: finite_non_neg(media.safe_top_px),
            safe_right: finite_non_neg(media.safe_right_px),
            safe_bottom: finite_non_neg(media.safe_bottom_px),
            safe_left: finite_non_neg(media.safe_left_px),
            kb_bottom: finite_non_neg(media.kb_bottom_px),
            scratch,
        }
    }

    #[inline(always)]
    pub(crate) fn eval_env(&self, cq_basis: (f32, f32)) -> CalcEvalEnv {
        CalcEvalEnv {
            vw: self.vw,
            vh: self.vh,
            dvh: self.dvh,
            svh: self.svh,
            lvh: self.lvh,
            cq_w: cq_basis.0,
            cq_h: cq_basis.1,
            safe_top: self.safe_top,
            safe_right: self.safe_right,
            safe_bottom: self.safe_bottom,
            safe_left: self.safe_left,
            kb_bottom: self.kb_bottom,
        }
    }

    /// Evaluates a Taffy [`CalcHandle`] against `basis` (zero heap allocations).
    #[inline]
    pub(in crate::taffy_store) fn resolve_handle(
        &self,
        store: &NodeStore,
        handle: CalcHandle,
        basis: f32,
    ) -> f32 {
        let Some(idx) = index_from_handle(handle) else {
            return 0.0;
        };
        let entry = {
            let scratch = self.scratch.borrow();
            let Some(&e) = scratch.entries.get(idx) else {
                return 0.0;
            };
            e
        };
        match entry {
            CalcEntry::Table {
                table_res,
                slot,
                cq_w_bits,
                cq_h_bits,
            } => {
                let Some(table) = store.resource::<CalcTable>(table_res) else {
                    return 0.0;
                };
                let Some(expr) = table.get(slot) else {
                    return 0.0;
                };
                let cq = (f32::from_bits(cq_w_bits), f32::from_bits(cq_h_bits));
                let env = self.eval_env(cq);
                expr.eval(basis, &env)
            }
            CalcEntry::TrackPair {
                is_max,
                a_raw,
                b_raw,
                cq_w_bits,
                cq_h_bits,
            } => {
                let cq = (f32::from_bits(cq_w_bits), f32::from_bits(cq_h_bits));
                let va = self.eval_track_length(Length(a_raw), basis, cq);
                let vb = self.eval_track_length(Length(b_raw), basis, cq);
                let out = if is_max { va.max(vb) } else { va.min(vb) };
                if out.is_finite() { out.max(0.0) } else { 0.0 }
            }
            CalcEntry::Clamp { size, min, max, floor } => {
                let calc = |h, b| self.resolve_handle(store, h, b);
                size.to_dim().maybe_resolve(basis, calc)
                    .unwrap_or(0.0)
                    .maybe_clamp(min.to_lpa().maybe_resolve(basis, calc), max.to_lpa().maybe_resolve(basis, calc))
                    .max(floor)
            }
        }
    }

    /// `size` within `min`, `max` and `floor`, resolved as soon as Taffy knows the basis.
    pub(crate) fn clamped(&self, size: Dimension, min: LengthPercentageAuto, max: LengthPercentageAuto, floor: f32) -> Dimension {
        Dimension::calc(self.scratch.borrow_mut().register_entry(CalcEntry::Clamp {
            size: SendCompact::from_dim(size),
            min: SendCompact::from_lpa(min),
            max: SendCompact::from_lpa(max),
            floor,
        }))
    }

    #[inline(always)]
    fn eval_track_length(&self, l: Length, basis: f32, cq_basis: (f32, f32)) -> f32 {
        if l.is_points() {
            l.value()
        } else if l.is_percent() {
            l.value() * basis / 100.0
        } else {
            self.resolve_unit_px(l, cq_basis).unwrap_or(0.0)
        }
    }

    /// Resolves a `min(a, b)` or `max(a, b)` grid track function: `%`-free pairs fold eagerly to
    /// pixels; `%`-containing pairs register a [`CalcHandle`] in [`CalcScratch`].
    #[inline]
    pub(crate) fn resolve_track_pair(
        &self,
        is_max: bool,
        a: Length,
        b: Length,
        cq_basis: (f32, f32),
    ) -> ResolvedCalc {
        if !a.is_percent() && !b.is_percent() {
            let va = self.eval_track_length(a, 0.0, cq_basis);
            let vb = self.eval_track_length(b, 0.0, cq_basis);
            let out = if is_max { va.max(vb) } else { va.min(vb) };
            ResolvedCalc::FoldedPx(if out.is_finite() { out.max(0.0) } else { 0.0 })
        } else {
            let h = self
                .scratch
                .borrow_mut()
                .register_track_pair(is_max, a, b, cq_basis);
            ResolvedCalc::Handle(h)
        }
    }

    /// Resolves a container-relative or viewport-relative [`Length`] to logical pixels.
    #[inline(always)]
    pub(crate) fn resolve_unit_px(&self, l: Length, cq_basis: (f32, f32)) -> Option<f32> {
        if let Some(unit) = l.container_unit() {
            let basis = match unit {
                ContainerUnit::Cqw | ContainerUnit::Cqi => cq_basis.0,
                ContainerUnit::Cqh | ContainerUnit::Cqb => cq_basis.1,
            };
            return Some(l.value() * basis / 100.0);
        }
        l.resolve_viewport(self.vw, self.vh, self.dvh, self.svh, self.lvh)
    }

    /// Resolves a `Length::calc(slot)` into either a folded pixel value (for `%`-free expressions)
    /// or a registered [`CalcHandle`] (for `%`-containing expressions).
    #[inline]
    pub(crate) fn resolve_calc_slot(
        &self,
        found: Option<(ResourceId, CalcExprView<'_>)>,
        slot: u16,
        cq_basis: (f32, f32),
    ) -> Option<ResolvedCalc> {
        let (table_res, expr) = found?;
        if !expr.uses_percent() {
            let env = self.eval_env(cq_basis);
            Some(ResolvedCalc::FoldedPx(expr.eval(0.0, &env)))
        } else {
            let handle = self.scratch.borrow_mut().register(table_res, slot, cq_basis);
            Some(ResolvedCalc::Handle(handle))
        }
    }

    /// Converts a [`Length`] into a Taffy [`Dimension`] (supporting viewport, container, intrinsic
    /// sizing keywords, and `%`-folded / handle-backed `calc()`).
    #[inline]
    pub(crate) fn to_dimension(
        self,
        l: Length,
        cq_basis: (f32, f32),
        lookup_calc: impl FnOnce(u16) -> Option<(ResourceId, CalcExprView<'a>)>,
    ) -> Dimension {
        if l.is_points() {
            Dimension::length(l.value())
        } else if l.is_percent() {
            Dimension::percent(l.value() / 100.0)
        } else if let Some(px) = self.resolve_unit_px(l, cq_basis) {
            Dimension::length(px)
        } else if l.is_min_content() {
            Dimension::min_content()
        } else if l.is_max_content() {
            Dimension::max_content()
        } else if l.is_fit_content() {
            match l.fit_content_limit() {
                Some(px) => Dimension::fit_content_px(px),
                None => Dimension::fit_content(),
            }
        } else if let Some(slot) = l.calc_slot() {
            match self.resolve_calc_slot(lookup_calc(slot), slot, cq_basis) {
                Some(ResolvedCalc::FoldedPx(px)) => Dimension::length(px),
                Some(ResolvedCalc::Handle(h)) => Dimension::calc(h),
                None => Dimension::auto(),
            }
        } else {
            Dimension::auto()
        }
    }

    /// Converts a [`Length`] into a Taffy [`LengthPercentageAuto`].
    #[inline]
    pub(crate) fn to_lpa(
        self,
        l: Length,
        cq_basis: (f32, f32),
        lookup_calc: impl FnOnce(u16) -> Option<(ResourceId, CalcExprView<'a>)>,
    ) -> LengthPercentageAuto {
        if l.is_points() {
            LengthPercentageAuto::length(l.value())
        } else if l.is_percent() {
            LengthPercentageAuto::percent(l.value() / 100.0)
        } else if let Some(px) = self.resolve_unit_px(l, cq_basis) {
            LengthPercentageAuto::length(px)
        } else if let Some(slot) = l.calc_slot() {
            match self.resolve_calc_slot(lookup_calc(slot), slot, cq_basis) {
                Some(ResolvedCalc::FoldedPx(px)) => LengthPercentageAuto::length(px),
                Some(ResolvedCalc::Handle(h)) => LengthPercentageAuto::calc(h),
                None => LengthPercentageAuto::auto(),
            }
        } else {
            LengthPercentageAuto::auto()
        }
    }

    /// Converts a [`Length`] into a Taffy [`LengthPercentage`].
    #[inline]
    pub(crate) fn to_lp(
        self,
        l: Length,
        cq_basis: (f32, f32),
        lookup_calc: impl FnOnce(u16) -> Option<(ResourceId, CalcExprView<'a>)>,
    ) -> LengthPercentage {
        if l.is_percent() {
            LengthPercentage::percent(l.value() / 100.0)
        } else if l.is_points() {
            LengthPercentage::length(l.value())
        } else if let Some(px) = self.resolve_unit_px(l, cq_basis) {
            LengthPercentage::length(px)
        } else if let Some(slot) = l.calc_slot() {
            match self.resolve_calc_slot(lookup_calc(slot), slot, cq_basis) {
                Some(ResolvedCalc::FoldedPx(px)) => LengthPercentage::length(px),
                Some(ResolvedCalc::Handle(h)) => LengthPercentage::calc(h),
                None => LengthPercentage::length(0.0),
            }
        } else {
            LengthPercentage::length(0.0)
        }
    }
}

/// Output of resolving a `Length::calc(slot)` expression.
#[derive(Debug, Clone, Copy)]
pub(crate) enum ResolvedCalc {
    /// Percentage-free expression folded eagerly to logical pixels.
    FoldedPx(f32),
    /// Percentage-dependent expression registered in [`CalcScratch`].
    Handle(CalcHandle),
}
