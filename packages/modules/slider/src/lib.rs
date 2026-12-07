//! Semantic native slider schema (`nv.slider`), [`SliderEvent`] ABI, and pure-Rust range math
//! for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-slider` is a pure-spec capability module with zero backend or UI-kit dependencies.
//! It defines the [`Slider`] word table (`#[derive(NvTable)]`), [`SliderEvent`] (`Change`,
//! `Commit`), [`SliderEventBufExt`], [`policy::SLIDER_POLICY`], and opt-in `SliderMeasureHook`
//! (`feature = "layout"`).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(feature = "layout")]
pub mod layout_hooks;
pub mod policy;
mod types;

use nativeview_abi::{
    EventBatchBuf, EventFlags, Key64, NodeId, SurfaceId, TimestampUs, ValidatedEvent,
};
use nativeview_store::{NvTable, Rgba, Str};

#[cfg(feature = "layout")]
pub use layout_hooks::SliderMeasureHook;
pub use types::{
    SliderEvent, decode_slider_value, encode_slider_value, normalize_slider_bounds,
    quantize_slider_value, slider_fraction,
};

/// Semantic native slider node table (`nv.slider`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.slider",
    storage = "sparse",
    flags = "publish",
    priority = 94,
    events = SliderEvent
)]
pub struct Slider {
    /// Current slider value within `[min, max]`.
    #[effect(paint, semantics)]
    pub value: f32,
    /// Minimum slider bound (default `0.0`).
    #[effect(paint, semantics)]
    #[default(0.0)]
    pub min: f32,
    /// Maximum slider bound (default `100.0`).
    #[effect(paint, semantics)]
    #[default(100.0)]
    pub max: f32,
    /// Quantization step increment (`0.0` or non-positive means continuous).
    #[effect(semantics)]
    #[default(0.0)]
    pub step: f32,
    /// Whether user interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Whether the slider is oriented vertically (`true`) or horizontally (`false`).
    #[effect(measure, paint, semantics)]
    pub vertical: bool,
    /// Accessible fallback label attached directly to the slider row.
    #[effect(paint, semantics)]
    pub label: Str,
    /// Optional custom accent tint color for the active fill track.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

/// Decodes a [`ValidatedEvent`] as `(SliderEvent, f32)` when it targets [`Slider::KEY`] with a
/// finite encoded `f32` value in `payload[0]`.
#[inline]
pub fn slider_event_value(ev: &ValidatedEvent<'_>) -> Option<(SliderEvent, f32)> {
    let kind = ev.as_event::<SliderEvent>(Slider::KEY)?;
    let value = decode_slider_value(ev.payload()[0])?;
    Some((kind, value))
}

/// Extension helpers for emitting [`SliderEvent`] records into an [`EventBatchBuf`].
pub trait SliderEventBufExt {
    /// Appends a [`SliderEvent::Change`] event carrying `value` in `payload[0]`.
    fn push_slider_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: f32,
    );

    /// Appends a [`SliderEvent::Commit`] event carrying `value` in `payload[0]`.
    fn push_slider_commit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: f32,
    );
}

impl SliderEventBufExt for EventBatchBuf {
    #[inline]
    fn push_slider_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: f32,
    ) {
        self.push_event(
            Slider::KEY,
            surface,
            node,
            timestamp,
            SliderEvent::Change,
            EventFlags::EMPTY,
            [encode_slider_value(value), 0, 0, 0, 0, 0],
            &[],
        );
    }

    #[inline]
    fn push_slider_commit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: f32,
    ) {
        self.push_event(
            Slider::KEY,
            surface,
            node,
            timestamp,
            SliderEvent::Commit,
            EventFlags::EMPTY,
            [encode_slider_value(value), 0, 0, 0, 0, 0],
            &[],
        );
    }
}

const _: () = assert!(Slider::DESC.key.0 == Key64::of("nv.slider").0);
const _: () = assert!(Slider::DESC.fields.len() == 8);
const _: () = assert!(core::mem::size_of::<SliderEvent>() == 1);

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    #[test]
    fn slider_table_defaults_roundtrip_and_events() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<Slider>(def_n);
        SliderValue {
            value: 42.5,
            min: 10.0,
            max: 90.0,
            step: 2.5,
            disabled: true,
            vertical: true,
            label: "Gain".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let def_row = store.try_row::<Slider>(def_n).expect("default slider row");
        assert_eq!(def_row.value(), 0.0);
        assert_eq!(def_row.min(), 0.0);
        assert_eq!(def_row.max(), 100.0);
        assert_eq!(def_row.step(), 0.0);
        assert!(!def_row.disabled());
        assert!(!def_row.vertical());
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<Slider>(n).expect("written slider row");
        assert_eq!(row.value(), 42.5);
        assert_eq!(row.min(), 10.0);
        assert_eq!(row.max(), 90.0);
        assert_eq!(row.step(), 2.5);
        assert!(row.disabled());
        assert!(row.vertical());
        assert_eq!(row.label(), "Gain");
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));

        let mut batch = EventBatchBuf::new();
        batch.push_slider_change(SurfaceId::ROOT, n, TimestampUs(10), 45.0);
        batch.push_slider_commit(SurfaceId::ROOT, n, TimestampUs(20), 47.5);
        let validated = batch.as_validated();
        assert_eq!(slider_event_value(&validated.get(0).unwrap()), Some((SliderEvent::Change, 45.0)));
        assert_eq!(slider_event_value(&validated.get(1).unwrap()), Some((SliderEvent::Commit, 47.5)));
    }

    #[test]
    fn slider_codec_quantize_and_fraction_handle_edge_cases() {
        assert_eq!(decode_slider_value(encode_slider_value(37.25)), Some(37.25));
        assert_eq!(encode_slider_value(-0.0), 0.0_f32.to_bits());
        assert_eq!(decode_slider_value((-0.0_f32).to_bits()).unwrap().to_bits(), 0.0_f32.to_bits());
        assert_eq!(decode_slider_value(encode_slider_value(f32::NAN)), None);
        assert_eq!(decode_slider_value(encode_slider_value(f32::INFINITY)), None);
        assert_eq!(decode_slider_value(encode_slider_value(f32::NEG_INFINITY)), None);

        // Normal stepped quantization & fair near-max snap on non-dividing steps.
        assert_eq!(quantize_slider_value(23.0, 0.0, 100.0, 5.0), 25.0);
        assert_eq!(quantize_slider_value(9.4, 0.0, 10.0, 3.0), 9.0);
        assert_eq!(quantize_slider_value(9.6, 0.0, 10.0, 3.0), 10.0);
        assert_eq!(quantize_slider_value(9.99, 0.0, 10.0, 3.0), 10.0);
        assert_eq!(quantize_slider_value(10.0, 0.0, 10.0, 3.0), 10.0);
        assert_eq!(quantize_slider_value(150.0, 0.0, 100.0, 5.0), 100.0);
        assert_eq!(quantize_slider_value(-10.0, 0.0, 100.0, 5.0), 0.0);
        // Continuous when step <= 0 or NaN.
        assert_eq!(quantize_slider_value(12.34, 0.0, 100.0, 0.0), 12.34);
        assert_eq!(quantize_slider_value(12.34, 0.0, 100.0, f32::NAN), 12.34);
        // Inverted bounds and non-finite inputs stay safe.
        assert_eq!(quantize_slider_value(23.0, 100.0, 0.0, 5.0), 25.0);
        assert_eq!(quantize_slider_value(f32::NAN, 10.0, 50.0, 5.0), 10.0);
        assert_eq!(quantize_slider_value(25.0, f32::NAN, 50.0, 5.0), 0.0);

        assert!((slider_fraction(50.0, 0.0, 100.0) - 0.5).abs() < 1e-6);
        assert!((slider_fraction(50.0, 100.0, 0.0) - 0.5).abs() < 1e-6);
        assert_eq!(slider_fraction(f32::NAN, 0.0, 100.0), 0.0);
        assert_eq!(slider_fraction(50.0, 10.0, 10.0), 0.0);
        assert_eq!(slider_fraction(200.0, 0.0, 100.0), 1.0);
        assert_eq!(slider_fraction(-50.0, 0.0, 100.0), 0.0);
        // Overflowing f32 span stays finite.
        assert!((slider_fraction(0.0, -f32::MAX, f32::MAX) - 0.5).abs() < 1e-5);
    }
}
