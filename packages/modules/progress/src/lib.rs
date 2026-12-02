//! Standalone progress indicator capability (`packages/modules/progress`).
//!
//! Pure-spec root crate with zero backend, Dioxus, or `nve-ui` dependencies: defines [`Progress`]
//! (`#[derive(NveTable)]`, `nve.progress`), [`ProgressRow`], and deterministic `fraction_at`
//! evaluation for determinate, indeterminate, and timer-interval progress.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nve_store::{NodeId, NveTable, Rgba, Transaction};

/// Progress indicator node table (`nve.progress`).
#[derive(NveTable)]
#[nve_table(name = "nve.progress", storage = "sparse", flags = "publish")]
pub struct Progress {
    #[effect(paint)]
    pub value: f32,
    #[effect(paint)]
    #[default(1.0)]
    pub total: f32,
    #[effect(paint)]
    pub indeterminate: bool,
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
    #[inline]
    pub fn compute_fraction(
        value: f32,
        total: f32,
        indeterminate: bool,
        timer_start_s: i64,
        timer_end_s: i64,
        now_epoch_s: i64,
    ) -> Option<f32> {
        if indeterminate {
            return None;
        }
        if timer_end_s > timer_start_s {
            let span = i128::from(timer_end_s) - i128::from(timer_start_s);
            let elapsed = (i128::from(now_epoch_s) - i128::from(timer_start_s)).clamp(0, span);
            return Some((elapsed as f64 / span as f64) as f32);
        }
        if !value.is_finite() || !total.is_finite() || total <= 0.0 {
            return Some(0.0);
        }
        let ratio = f64::from(value) / f64::from(total);
        Some(ratio.clamp(0.0, 1.0) as f32)
    }

    /// Evaluates [`Self::compute_fraction`] for this struct's fields at `now_epoch_s`.
    #[inline]
    pub fn fraction_at(&self, now_epoch_s: i64) -> Option<f32> {
        Self::compute_fraction(
            self.value,
            self.total,
            self.indeterminate,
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
            self.timer_start_s(),
            self.timer_end_s(),
            now_epoch_s,
        )
    }
}

/// Authored values of one [`Progress`] row, compared by value for zero-churn table writes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProgressRow {
    pub value: f32,
    pub total: f32,
    pub indeterminate: bool,
    pub timer_start_s: i64,
    pub timer_end_s: i64,
    pub tint: Option<Rgba>,
}

impl Default for ProgressRow {
    fn default() -> Self {
        Self {
            value: 0.0,
            total: 1.0,
            indeterminate: false,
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
            .timer_start_s(row.timer_start_s)
            .timer_end_s(row.timer_end_s)
            .tint(row.tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::{ChangeSet, NodeStore};

    #[test]
    fn fraction_at_handles_determinate_timer_and_indeterminate() {
        // Indeterminate always wins.
        assert_eq!(Progress::compute_fraction(50.0, 100.0, true, 100, 200, 150), None);
        // Determinate clamping & degenerate guards.
        assert_eq!(Progress::compute_fraction(25.0, 100.0, false, 0, 0, 0), Some(0.25));
        assert_eq!(Progress::compute_fraction(-5.0, 100.0, false, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(250.0, 100.0, false, 0, 0, 0), Some(1.0));
        assert_eq!(Progress::compute_fraction(f32::NAN, 100.0, false, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(10.0, 0.0, false, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(10.0, -4.0, false, 0, 0, 0), Some(0.0));
        assert_eq!(Progress::compute_fraction(10.0, f32::INFINITY, false, 0, 0, 0), Some(0.0));
        // Timer interval clamping before start, mid-way, and after end.
        assert_eq!(Progress::compute_fraction(0.0, 1.0, false, 1000, 1100, 900), Some(0.0));
        assert_eq!(Progress::compute_fraction(0.0, 1.0, false, 1000, 1100, 1025), Some(0.25));
        assert_eq!(Progress::compute_fraction(0.0, 1.0, false, 1000, 1100, 1200), Some(1.0));
        // Extreme i64 range does not overflow.
        let mid = Progress::compute_fraction(0.0, 1.0, false, i64::MIN, i64::MAX, 0)
            .expect("extreme range");
        assert!((mid - 0.5).abs() < 1e-6);
    }

    #[test]
    fn progress_table_defaults_and_row_roundtrip() {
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
        assert_eq!(def_row.timer_start_s(), 0);
        assert_eq!(def_row.timer_end_s(), 0);
        assert_eq!(def_row.tint(), None);
        assert!(!def_row.has_timer_interval());

        let row = store.try_row::<Progress>(timer_n).expect("timer progress");
        assert!(row.has_timer_interval());
        assert_eq!(row.timer_start_s(), 1_700_000_000);
        assert_eq!(row.timer_end_s(), 1_700_000_600);
        assert_eq!(row.tint(), Some(Rgba::rgb(0, 122, 255)));
        let half = row.fraction_at(1_700_000_300).expect("timer half");
        assert!((half - 0.5).abs() < 1e-6);
        assert_eq!(authored.fraction_at(1_700_000_300), Some(half));
    }
}
