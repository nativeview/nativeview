//! Circular and linear bounded gauge primitives for **Native View Engine**.
//!
//! `nativeview-gauge` defines the platform-agnostic [`Gauge`] (`nv.gauge`) sparse `NodeStore`
//! table, [`GaugeStyle`] presentation variants, owned [`GaugeValue`] snapshots, and branch-safe
//! fraction normalization (`f64` span arithmetic, clamping, and `NaN`/degenerate-bound safety)
//! shared across Web, Skia, Apple (CoreGraphics / SwiftUI), Android (Views / Compose / RemoteViews),
//! Windows (Direct2D), Linux (GTK4), Qt 6, and Flutter renderers.
//!
//! ![nativeview-gauge Circular, Arc, and Linear Styles](https://nativeview.org/assets/docs/module-gauge.svg)
//!
//! ## Quick Start
//!
//! Normalize arbitrary ranges safely and author a [`Gauge`] row in [`NodeStore`](nativeview_store::NodeStore):
//!
//! ```rust
//! use nativeview_gauge::{Gauge, GaugeStyle, GaugeValue};
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
//!
//! fn main() {
//!     // Clamp and normalize values into [0.0, 1.0] (NaN / inverted bounds safely yield 0.0).
//!     assert_eq!(Gauge::normalize(72.0, 0.0, 100.0), 0.72);
//!     assert_eq!(Gauge::normalize(f32::NAN, 0.0, 100.0), 0.0);
//!
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!
//!     GaugeValue {
//!         value: 72.0,
//!         min: 0.0,
//!         max: 100.0,
//!         style: GaugeStyle::CircularCapacity,
//!         label: "Battery".into(),
//!         value_text: "72%".into(),
//!         tint: Some(Rgba::rgb(52, 199, 89)),
//!     }
//!     .write(&mut tx, node);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<Gauge>(node).expect("gauge row");
//!     assert!((row.normalized_fraction() - 0.72).abs() < 1e-6);
//!     assert!(row.style().is_circular());
//! }
//! ```
//!
//! ## Key Types & Guides
//!
//! - [`Gauge`] — Sparse `nv.gauge` table storing numeric bounds, presentation style, labels, and tint.
//! - [`GaugeValue`] / [`GaugeRef`] / [`GaugeMut`] — Generated owned snapshot, zero-copy reader, and fluent writer.
//! - [`GaugeStyle`] — Circular arc, circular capacity ring, linear bar, and linear capacity bar styles.
//! - Full platform matrix, `view!` recipes, and troubleshooting: [Gauge Guide](https://nativeview.org/docs/modules/gauge).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

use nativeview_store::{NvTable, Rgba, Str, WordEnum};

/// Visual presentation style of a [`Gauge`].
///
/// Wire discriminants `0..=3` are mirrored into foreign host headers via `nv codegen abi`.
///
/// # Examples
///
/// ```rust
/// use nativeview_gauge::GaugeStyle;
///
/// let style = GaugeStyle::LinearCapacity;
/// assert!(style.is_linear());
/// assert!(style.is_capacity());
/// assert_eq!(style.as_str(), "linear-capacity");
/// ```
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

nativeview_store::impl_variant_cases!(
    GaugeStyle => Circular, CircularCapacity, Linear, LinearCapacity
);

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
///
/// Stores the current reading, `[min, max]` bounds, [`GaugeStyle`], accessible/display labels,
/// and optional accent tint on a node.
///
/// # Examples
///
/// ```rust
/// use nativeview_gauge::{Gauge, GaugeStyle};
/// use nativeview_store::{ChangeSet, NodeId, NodeStore};
///
/// let mut store = NodeStore::new();
/// let mut tx = store.tx();
/// let n = tx.create();
/// tx.set_children(NodeId::ROOT, &[n]);
/// tx.edit::<Gauge>(n).value(0.65).style(GaugeStyle::Linear).label("CPU");
/// tx.commit_into(&mut ChangeSet::default());
///
/// let row = store.try_row::<Gauge>(n).unwrap();
/// assert_eq!(row.normalized_fraction(), 0.65);
/// assert_eq!(row.label(), "CPU");
/// ```
#[derive(NvTable)]
#[nv_table(name = "nv.gauge", storage = "sparse", flags = "publish", priority = 90)]
pub struct Gauge {
    /// Current gauge reading within `[min, max]`.
    #[effect(paint)]
    pub value: f32,
    /// Lower bound of the gauge range (defaults to `0.0`).
    #[effect(paint)]
    pub min: f32,
    /// Upper bound of the gauge range (defaults to `1.0`).
    #[effect(paint)]
    #[default(1.0)]
    pub max: f32,
    /// Circular or linear presentation style.
    #[effect(paint)]
    pub style: GaugeStyle,
    /// Human-readable metric title or accessibility label.
    #[effect(paint)]
    pub label: Str,
    /// Optional formatted value string displayed inside or alongside the gauge (e.g. `"72%"`).
    #[effect(paint)]
    pub value_text: Str,
    /// Optional custom fill tint overriding the theme accent color.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

impl Gauge {
    /// Normalizes `value` within `[min, max]` into `[0.0, 1.0]`.
    ///
    /// Returns `0.0` if any input is non-finite (`NaN`, `±inf`) or `max <= min`.
    /// Uses `f64` subtraction internally so extreme finite bounds (`-f32::MAX..=f32::MAX`)
    /// never overflow `max - min`.
    ///
    /// # Examples
    ///
    /// ```rust
    /// use nativeview_gauge::Gauge;
    ///
    /// assert_eq!(Gauge::normalize(25.0, 0.0, 100.0), 0.25);
    /// assert_eq!(Gauge::normalize(150.0, 0.0, 100.0), 1.0);
    /// assert_eq!(Gauge::normalize(5.0, 10.0, 10.0), 0.0);
    /// ```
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
}

impl GaugeRef<'_> {
    /// Returns the normalized fraction in `[0.0, 1.0]`, clamping cleanly on `max <= min` or `NaN`.
    #[inline]
    pub fn normalized_fraction(&self) -> f32 {
        Gauge::normalize(self.value(), self.min(), self.max())
    }
}

impl GaugeValue {
    /// Returns the normalized fraction in `[0.0, 1.0]`.
    #[inline]
    pub fn normalized_fraction(&self) -> f32 {
        Gauge::normalize(self.value, self.min, self.max)
    }
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeId, NodeStore};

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
        let authored = GaugeValue {
            value: 72.0,
            min: 0.0,
            max: 100.0,
            style: GaugeStyle::LinearCapacity,
            label: "Battery".to_owned(),
            value_text: "72%".to_owned(),
            tint: Some(Rgba::rgb(52, 199, 89)),
        };
        authored.write(&mut tx, n);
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
        let nan_a = GaugeValue {
            value: f32::NAN,
            min: f32::NAN,
            max: f32::NAN,
            ..GaugeValue::default()
        };
        let nan_b = nan_a.clone();
        assert_eq!(nan_a, nan_b, "identical NaN GaugeRows must compare equal for reactive prop caching");
        let finite = GaugeValue { value: 0.5, ..GaugeValue::default() };
        assert_ne!(nan_a, finite);
    }
}
