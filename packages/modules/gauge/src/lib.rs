//! Standalone bounded gauge capability (`packages/modules/gauge`).
//!
//! Pure-spec root crate with zero backend, Dioxus, or `nativeview-ui` dependencies: defines [`GaugeStyle`]
//! (`#[derive(WordEnum)]`), [`Gauge`] (`#[derive(NvTable)]`, `nv.gauge`), [`GaugeRow`], and the
//! branch-safe fraction normalizer shared across all platform leaves.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nativeview_store::{NodeId, NvTable, Rgba, Str, Transaction, WordEnum};

/// Visual presentation style of a [`Gauge`].
///
/// Wire discriminants `0..=3` are mirrored into foreign host headers via `nv codegen abi`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum)]
pub enum GaugeStyle {
    /// Circular arc ring showing current progress within `[min, max]`.
    #[default]
    Circular = 0,
    /// Circular capacity ring (e.g. battery / storage indicator).
    CircularCapacity = 1,
    /// Horizontal linear bar gauge.
    Linear = 2,
    /// Horizontal linear capacity bar gauge.
    LinearCapacity = 3,
}

impl GaugeStyle {
    /// Returns `true` for circular variants (`Circular`, `CircularCapacity`).
    #[inline]
    pub const fn is_circular(self) -> bool {
        matches!(self, Self::Circular | Self::CircularCapacity)
    }

    /// Returns `true` for linear variants (`Linear`, `LinearCapacity`).
    #[inline]
    pub const fn is_linear(self) -> bool {
        matches!(self, Self::Linear | Self::LinearCapacity)
    }

    /// Returns `true` for capacity variants (`CircularCapacity`, `LinearCapacity`).
    #[inline]
    pub const fn is_capacity(self) -> bool {
        matches!(self, Self::CircularCapacity | Self::LinearCapacity)
    }

    /// Stable kebab-case style token used in DOM data attributes.
    #[inline]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Circular => "circular",
            Self::CircularCapacity => "circular-capacity",
            Self::Linear => "linear",
            Self::LinearCapacity => "linear-capacity",
        }
    }
}

/// Bounded gauge node table (`nv.gauge`).
#[derive(NvTable)]
#[nv_table(name = "nv.gauge", storage = "sparse", flags = "publish", priority = 90)]
pub struct Gauge {
    #[effect(paint)]
    pub value: f32,
    #[effect(paint)]
    pub min: f32,
    #[effect(paint)]
    #[default(1.0)]
    pub max: f32,
    #[effect(paint)]
    pub style: GaugeStyle,
    #[effect(paint)]
    pub label: Str,
    #[effect(paint)]
    pub value_text: Str,
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

impl Gauge {
    /// Normalizes `value` within `[min, max]` into `[0.0, 1.0]`.
    ///
    /// Returns `0.0` if any input is non-finite (`NaN`, `±inf`) or `max <= min`.
    /// Uses `f64` subtraction internally so extreme finite bounds (`-f32::MAX..=f32::MAX`)
    /// never overflow `max - min`.
    #[inline]
    pub fn normalize(value: f32, min: f32, max: f32) -> f32 {
        if !value.is_finite() || !min.is_finite() || !max.is_finite() || max <= min {
            return 0.0;
        }
        let span = f64::from(max) - f64::from(min);
        if !span.is_finite() || span <= 0.0 {
            return 0.0;
        }
        let ratio = (f64::from(value) - f64::from(min)) / span;
        let clamped = ratio.clamp(0.0, 1.0) as f32;
        if clamped == 0.0 { 0.0 } else { clamped }
    }

    /// Returns the normalized fraction in `[0.0, 1.0]` for this struct's scalar fields.
    #[inline]
    pub fn normalized_fraction(&self) -> f32 {
        Self::normalize(self.value, self.min, self.max)
    }
}

impl GaugeRef<'_> {
    /// Returns the normalized fraction in `[0.0, 1.0]`, clamping cleanly on `max <= min` or `NaN`.
    #[inline]
    pub fn normalized_fraction(&self) -> f32 {
        Gauge::normalize(self.value(), self.min(), self.max())
    }
}

/// Authored values of one [`Gauge`] row, compared by value (with bitwise `f32` equality so `NaN`
/// values still short-circuit `TableAttr` diffing) for zero-churn table writes.
#[derive(Debug, Clone)]
pub struct GaugeRow {
    pub value: f32,
    pub min: f32,
    pub max: f32,
    pub style: GaugeStyle,
    pub label: String,
    pub value_text: String,
    pub tint: Option<Rgba>,
}

impl PartialEq for GaugeRow {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.value.to_bits() == other.value.to_bits()
            && self.min.to_bits() == other.min.to_bits()
            && self.max.to_bits() == other.max.to_bits()
            && self.style == other.style
            && self.label == other.label
            && self.value_text == other.value_text
            && self.tint == other.tint
    }
}

impl Eq for GaugeRow {}

impl Default for GaugeRow {
    fn default() -> Self {
        Self {
            value: 0.0,
            min: 0.0,
            max: 1.0,
            style: GaugeStyle::Circular,
            label: String::new(),
            value_text: String::new(),
            tint: None,
        }
    }
}

impl GaugeRow {
    /// Returns the normalized fraction in `[0.0, 1.0]`.
    #[inline]
    pub fn normalized_fraction(&self) -> f32 {
        Gauge::normalize(self.value, self.min, self.max)
    }

    /// Writes `row` into the [`Gauge`] table of `node`.
    pub fn write(tx: &mut Transaction<'_>, node: NodeId, row: &Self) {
        tx.edit::<Gauge>(node)
            .value(row.value)
            .min(row.min)
            .max(row.max)
            .style(row.style)
            .label(&row.label)
            .value_text(&row.value_text)
            .tint(row.tint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    #[test]
    fn gauge_style_discriminants_and_predicates() {
        assert_eq!(GaugeStyle::Circular as u8, 0);
        assert_eq!(GaugeStyle::CircularCapacity as u8, 1);
        assert_eq!(GaugeStyle::Linear as u8, 2);
        assert_eq!(GaugeStyle::LinearCapacity as u8, 3);
        assert!(GaugeStyle::Circular.is_circular() && !GaugeStyle::Circular.is_capacity());
        assert!(
            GaugeStyle::CircularCapacity.is_circular() && GaugeStyle::CircularCapacity.is_capacity()
        );
        assert!(GaugeStyle::Linear.is_linear() && !GaugeStyle::Linear.is_capacity());
        assert!(GaugeStyle::LinearCapacity.is_linear() && GaugeStyle::LinearCapacity.is_capacity());
        assert_eq!(GaugeStyle::LinearCapacity.as_str(), "linear-capacity");
    }

    #[test]
    fn normalized_fraction_clamps_and_guards_degenerate_inputs() {
        assert_eq!(Gauge::normalize(50.0, 0.0, 100.0), 0.5);
        assert_eq!(Gauge::normalize(-10.0, 0.0, 100.0), 0.0);
        assert_eq!(Gauge::normalize(150.0, 0.0, 100.0), 1.0);
        assert_eq!(Gauge::normalize(0.0, -50.0, 50.0), 0.5);
        // Degenerate ranges & non-finite values always clamp cleanly to 0.0.
        assert_eq!(Gauge::normalize(5.0, 10.0, 10.0), 0.0);
        assert_eq!(Gauge::normalize(5.0, 20.0, 10.0), 0.0);
        assert_eq!(Gauge::normalize(f32::NAN, 0.0, 1.0), 0.0);
        assert_eq!(Gauge::normalize(0.5, f32::NAN, 1.0), 0.0);
        assert_eq!(Gauge::normalize(0.5, 0.0, f32::NAN), 0.0);
        assert_eq!(Gauge::normalize(f32::INFINITY, 0.0, 1.0), 0.0);
        assert_eq!(Gauge::normalize(0.5, f32::NEG_INFINITY, 1.0), 0.0);
        assert_eq!(Gauge::normalize(0.5, 0.0, f32::INFINITY), 0.0);
        // Extreme finite span must not overflow.
        assert!((Gauge::normalize(0.0, -f32::MAX, f32::MAX) - 0.5).abs() < 1e-6);
        // -0.0, -inf, and subnormal inputs stay finite, normalized, and non-negative-zero.
        let neg_zero = Gauge::normalize(-0.0, 0.0, 1.0);
        assert_eq!(neg_zero, 0.0);
        assert!(!neg_zero.is_sign_negative());
        assert_eq!(Gauge::normalize(f32::NEG_INFINITY, 0.0, 1.0), 0.0);
        assert_eq!(Gauge::normalize(0.5, 0.0, f32::NEG_INFINITY), 0.0);
        let sub_max = f32::MIN_POSITIVE * 0.5;
        let sub_val = sub_max * 0.5;
        assert!((Gauge::normalize(sub_val, 0.0, sub_max) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn gauge_table_defaults_and_row_roundtrip() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<Gauge>(def_n);
        let authored = GaugeRow {
            value: 72.0,
            min: 0.0,
            max: 100.0,
            style: GaugeStyle::LinearCapacity,
            label: "Battery".to_owned(),
            value_text: "72%".to_owned(),
            tint: Some(Rgba::rgb(52, 199, 89)),
        };
        GaugeRow::write(&mut tx, n, &authored);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let def_row = store.try_row::<Gauge>(def_n).expect("default gauge row");
        assert_eq!(def_row.value(), 0.0);
        assert_eq!(def_row.min(), 0.0);
        assert_eq!(def_row.max(), 1.0);
        assert_eq!(def_row.style(), GaugeStyle::Circular);
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.value_text(), "");
        assert_eq!(def_row.tint(), None);
        assert_eq!(def_row.normalized_fraction(), 0.0);

        let row = store.try_row::<Gauge>(n).expect("written gauge row");
        assert_eq!(row.value(), 72.0);
        assert_eq!(row.min(), 0.0);
        assert_eq!(row.max(), 100.0);
        assert_eq!(row.style(), GaugeStyle::LinearCapacity);
        assert_eq!(row.label(), "Battery");
        assert_eq!(row.value_text(), "72%");
        assert_eq!(row.tint(), Some(Rgba::rgb(52, 199, 89)));
        assert!((row.normalized_fraction() - 0.72).abs() < 1e-6);
        assert_eq!(authored.normalized_fraction(), row.normalized_fraction());
    }

    #[test]
    fn gauge_row_partial_eq_compares_floats_bitwise_including_nan() {
        let nan_a = GaugeRow {
            value: f32::NAN,
            min: f32::NAN,
            max: f32::NAN,
            ..GaugeRow::default()
        };
        let nan_b = nan_a.clone();
        assert_eq!(nan_a, nan_b, "identical NaN GaugeRows must compare equal for TableAttr caching");
        let finite = GaugeRow { value: 0.5, ..GaugeRow::default() };
        assert_ne!(nan_a, finite);
    }
}
