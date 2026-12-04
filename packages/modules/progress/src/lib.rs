//! Standalone progress indicator capability (`packages/modules/progress`).
//!
//! Pure-spec root crate with zero backend, Dioxus, or `nativeview-ui` dependencies: defines [`Progress`]
//! (`#[derive(NvTable)]`, `nv.progress`), [`ProgressRow`], and deterministic `fraction_at`
//! evaluation for determinate, indeterminate, and timer-interval progress.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod tick_hook;

pub use tick_hook::ProgressTickHook;

use nativeview_store::{NodeId, NvTable, Rgba, Transaction};

/// Progress indicator node table (`nv.progress`).
#[derive(NvTable)]
#[nv_table(name = "nv.progress", storage = "sparse", flags = "publish", priority = 85)]
pub struct Progress {
    #[effect(paint)]
    pub value: f32,
    #[effect(paint)]
    #[default(1.0)]
    pub total: f32,
    #[effect(paint)]
    pub indeterminate: bool,
    #[effect(paint)]
    pub counts_down: bool,
    #[effect(paint)]
    pub timer_start_s: i64,
    #[effect(paint)]
    pub timer_end_s: i64,
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

impl Progress {
    /// Computes the resolved progress fraction in `[0.0, 1.0]` at `now_epoch_s`.
    ///
    /// Precedence:
    /// 1. `indeterminate == true` returns `None`.
    /// 2. `timer_end_s > timer_start_s` interpolates `(now - start) / (end - start)` clamped to
    ///    `[0.0, 1.0]` using `i128` arithmetic (overflow-safe for arbitrary `i64` epochs).
    /// 3. Otherwise computes `value / total` clamped to `[0.0, 1.0]`, returning `Some(0.0)` when
    ///    either operand is non-finite or `total <= 0.0`.
    /// 4. When `counts_down == true` (on a valid timer or determinate range), returns `1.0 - frac`.
    #[inline]
    pub fn compute_fraction(
        value: f32,
        total: f32,
        indeterminate: bool,
        counts_down: bool,
        timer_start_s: i64,
        timer_end_s: i64,
        now_epoch_s: i64,
    ) -> Option<f32> {
        if indeterminate {
            return None;
        }
        let frac = if timer_end_s > timer_start_s {
            let span = i128::from(timer_end_s) - i128::from(timer_start_s);
            let elapsed = (i128::from(now_epoch_s) - i128::from(timer_start_s)).clamp(0, span);
            (elapsed as f64 / span as f64) as f32
        } else {
            if !value.is_finite() || !total.is_finite() || total <= 0.0 {
                return Some(0.0);
            }
            (f64::from(value) / f64::from(total)).clamp(0.0, 1.0) as f32
        };
        let resolved = if counts_down { 1.0 - frac } else { frac };
        Some(if resolved == 0.0 { 0.0 } else { resolved })
    }

    /// Evaluates [`Self::compute_fraction`] for this struct's fields at `now_epoch_s`.
    #[inline]
    pub fn fraction_at(&self, now_epoch_s: i64) -> Option<f32> {
        Self::compute_fraction(
            self.value,
            self.total,
            self.indeterminate,
            self.counts_down,
            self.timer_start_s,
            self.timer_end_s,
            now_epoch_s,
        )
    }
}

impl ProgressRef<'_> {
    /// Returns `true` when this progress row is driven by an active `[timer_start_s, timer_end_s]`
    /// interval (and is not indeterminate).
    #[inline]
    pub fn has_timer_interval(&self) -> bool {
        !self.indeterminate() && self.timer_end_s() > self.timer_start_s()
    }

    /// Evaluates the progress fraction in `[0.0, 1.0]` at `now_epoch_s`, or `None` if indeterminate.
    #[inline]
    pub fn fraction_at(&self, now_epoch_s: i64) -> Option<f32> {
        Progress::compute_fraction(
            self.value(),
            self.total(),
            self.indeterminate(),
            self.counts_down(),
            self.timer_start_s(),
            self.timer_end_s(),
            now_epoch_s,
        )
    }
}

/// Authored values of one [`Progress`] row, compared by value (with bitwise `f32` equality so
/// `NaN` values still short-circuit `TableAttr` diffing) for zero-churn table writes.
#[derive(Debug, Clone, Copy)]
pub struct ProgressRow {
    pub value: f32,
    pub total: f32,
    pub indeterminate: bool,
    pub counts_down: bool,
    pub timer_start_s: i64,
    pub timer_end_s: i64,
    pub tint: Option<Rgba>,
}

impl PartialEq for ProgressRow {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.value.to_bits() == other.value.to_bits()
            && self.total.to_bits() == other.total.to_bits()
            && self.indeterminate == other.indeterminate
            && self.counts_down == other.counts_down
            && self.timer_start_s == other.timer_start_s
            && self.timer_end_s == other.timer_end_s
            && self.tint == other.tint
    }
}

impl Eq for ProgressRow {}

impl Default for ProgressRow {
    fn default() -> Self {
        Self {
            value: 0.0,
            total: 1.0,
            indeterminate: false,
            counts_down: false,
            timer_start_s: 0,
            timer_end_s: 0,
            tint: None,
        }
    }
}

impl ProgressRow {
    /// Evaluates the progress fraction at `now_epoch_s`, or `None` when indeterminate.
    #[inline]
    pub fn fraction_at(&self, now_epoch_s: i64) -> Option<f32> {
        Progress::compute_fraction(
            self.value,
            self.total,
            self.indeterminate,
            self.counts_down,
            self.timer_start_s,
            self.timer_end_s,
            now_epoch_s,
        )
    }

    /// Writes `row` into the [`Progress`] table of `node`.
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) {
        tx.edit::<Progress>(node)
            .value(row.value)
            .total(row.total)
            .indeterminate(row.indeterminate)
            .counts_down(row.counts_down)
            .timer_start_s(row.timer_start_s)
            .timer_end_s(row.timer_end_s)
            .tint(row.tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    #[test]
    fn fraction_at_handles_determinate_timer_counts_down_and_indeterminate() {
        // Indeterminate always wins (even with counts_down).
        assert_eq!(Progress::compute_fraction(50.0, 100.0, true, false, 100, 200, 150), None);
        assert_eq!(Progress::compute_fraction(50.0, 100.0, true, true, 100, 200, 150), None);
        // Determinate clamping & degenerate guards.
        assert_eq!(Progress::compute_fraction(25.0, 100.0, false, false, 0, 0, 0), Some(0.25));
        assert_eq!(Progress::compute_fraction(-5.0, 100.0, false, false, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(250.0, 100.0, false, false, 0, 0, 0), Some(1.0));
        assert_eq!(Progress::compute_fraction(f32::NAN, 100.0, false, false, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(10.0, 0.0, false, false, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(10.0, -4.0, false, false, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(10.0, f32::INFINITY, false, false, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(10.0, f32::NEG_INFINITY, false, false, 0, 0, 0), Some(0.0));
        // Degenerate bounds still yield 0.0 even when counts_down is true.
        assert_eq!(Progress::compute_fraction(10.0, 0.0, false, true, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(10.0, -4.0, false, true, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(f32::NAN, 100.0, false, true, 0, 0, 0), Some(0.0));
        // -0.0 normalizes cleanly to +0.0.
        let nz = Progress::compute_fraction(-0.0, 100.0, false, false, 0, 0, 0).expect("zero");
        assert_eq!(nz, 0.0);
        assert!(!nz.is_sign_negative());
        // counts_down inverts determinate and timer intervals.
        assert_eq!(Progress::compute_fraction(25.0, 100.0, false, true, 0, 0, 0), Some(0.75));
        assert_eq!(Progress::compute_fraction(0.0, 100.0, false, true, 0, 0, 0), Some(1.0));
        assert_eq!(Progress::compute_fraction(100.0, 100.0, false, true, 0, 0, 0), Some(0.0));
        // Timer interval clamping before start, mid-way, and after end.
        assert_eq!(Progress::compute_fraction(0.0, 1.0, false, false, 1000, 1100, 900), Some(0.0));
        assert_eq!(Progress::compute_fraction(0.0, 1.0, false, false, 1000, 1100, 1025), Some(0.25));
        assert_eq!(Progress::compute_fraction(0.0, 1.0, false, false, 1000, 1100, 1200), Some(1.0));
        assert_eq!(Progress::compute_fraction(0.0, 1.0, false, true, 1000, 1100, 900), Some(1.0));
        assert_eq!(Progress::compute_fraction(0.0, 1.0, false, true, 1000, 1100, 1025), Some(0.75));
        assert_eq!(Progress::compute_fraction(0.0, 1.0, false, true, 1000, 1100, 1200), Some(0.0));
        // Extreme i64 range does not overflow.
        let mid = Progress::compute_fraction(0.0, 1.0, false, false, i64::MIN, i64::MAX, 0)
            .expect("extreme range");
        assert!((mid - 0.5).abs() < 1e-6);
    }

    #[test]
    fn progress_table_defaults_and_row_roundtrip() {
        // `counts_down` packs into the existing bool word (no extra words beyond the 8 base words).
        assert_eq!(<Progress as NvTable>::DESC.defaults.len(), 8);

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let timer_n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, timer_n]);
        let _ = tx.edit::<Progress>(def_n);
        let authored = ProgressRow {
            value: 0.0,
            total: 1.0,
            indeterminate: false,
            counts_down: true,
            timer_start_s: 1_700_000_000,
            timer_end_s: 1_700_000_600,
            tint: Some(Rgba::rgb(0, 122, 255)),
        };
        ProgressRow::write(&mut tx, timer_n, &authored);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let def_row = store.try_row::<Progress>(def_n).expect("default progress");
        assert_eq!(def_row.value(), 0.0);
        assert_eq!(def_row.total(), 1.0);
        assert!(!def_row.indeterminate());
        assert!(!def_row.counts_down());
        assert_eq!(def_row.timer_start_s(), 0);
        assert_eq!(def_row.timer_end_s(), 0);
        assert_eq!(def_row.tint(), None);
        assert!(!def_row.has_timer_interval());

        let row = store.try_row::<Progress>(timer_n).expect("timer progress");
        assert!(row.has_timer_interval());
        assert!(row.counts_down());
        assert_eq!(row.timer_start_s(), 1_700_000_000);
        assert_eq!(row.timer_end_s(), 1_700_000_600);
        assert_eq!(row.tint(), Some(Rgba::rgb(0, 122, 255)));
        let quarter = row.fraction_at(1_700_000_150).expect("timer countdown");
        assert!((quarter - 0.75).abs() < 1e-6);
        assert_eq!(authored.fraction_at(1_700_000_150), Some(quarter));
    }

    #[test]
    fn progress_row_partial_eq_compares_floats_bitwise_including_nan() {
        let nan_a = ProgressRow {
            value: f32::NAN,
            total: f32::NAN,
            ..ProgressRow::default()
        };
        let nan_b = nan_a;
        assert_eq!(nan_a, nan_b, "identical NaN ProgressRows must compare equal for TableAttr caching");
        let finite = ProgressRow { value: 0.25, ..ProgressRow::default() };
        assert_ne!(nan_a, finite);
    }
}
