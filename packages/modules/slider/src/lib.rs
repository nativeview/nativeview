//! Semantic native slider schema (`nv.slider`), [`SliderEvent`] ABI, range math, cross-host
//! policy, and opt-in layout measurement for [Native View Engine](https://docs.rs/nativeview).
//!
//! `nativeview-slider` is a pure-spec capability module with zero backend or UI-kit dependencies.
//! Use it directly when building custom runtimes, host plugins, or headless tests, or use
//! `NativeSlider` in `nativeview-ui` for `view!` apps.
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
//! use nativeview_slider::{
//!     Slider, SliderEvent, SliderEventBufExt, SliderValue, slider_event_value, slider_fraction,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
//!
//! fn main() {
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!
//!     SliderValue {
//!         value: 50.0,
//!         min: 0.0,
//!         max: 100.0,
//!         step: 5.0,
//!         disabled: false,
//!         vertical: false,
//!         label: "Volume".to_owned(),
//!         tint: Some(Rgba::rgb(37, 99, 235)),
//!         ..Default::default()
//!     }
//!     .write(&mut tx, node);
//!     tx.edit::<Slider>(node)
//!         .listen(SliderEvent::Change)
//!         .listen(SliderEvent::Commit);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<Slider>(node).expect("slider row");
//!     assert!((slider_fraction(row.value(), row.min(), row.max()) - 0.5).abs() < 1e-6);
//!
//!     let mut events = EventBatchBuf::new();
//!     events.push_slider_change(SurfaceId::ROOT, node, TimestampUs(100), 65.0);
//!     let ev = events.as_validated();
//!     assert_eq!(slider_event_value(&ev.get(0).expect("event")), Some((SliderEvent::Change, 65.0)));
//! }
//! ```
//!
//! # Platforms
//!
//! Platform leaves live alongside this crate for Web (`<input type="range">`), Skia (paint-only),
//! macOS (`NSSlider`), iOS (`UISlider`), SwiftUI (`Slider`), Android (`SeekBar` and Jetpack
//! Compose `Slider`), Windows (Win32 `TRACKBAR_CLASSW` + Direct2D fallback), Linux (`GtkScale`),
//! Qt (`QSlider` + Qt Quick paint-only), and Flutter (`Slider.adaptive`). Enable `feature = "layout"`
//! for zero-allocation intrinsic sizing via `SliderMeasureHook`.
//!
//! For full guides, platform details, recipes, and troubleshooting, see the
//! [Slider module documentation](https://nativeview.org/docs/modules/slider).

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
}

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
    SliderEvent, SliderStyle, decode_slider_value, encode_slider_value, fluid_icon_nudge,
    fluid_track_thickness, normalize_slider_bounds, quantize_slider_ticks, quantize_slider_value,
    rubber_band_stretch, slider_fill_span, slider_fraction, slider_neutral_fraction,
    slider_tick_fraction,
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
    /// Visual and interaction style (`SliderStyle::Default` or `SliderStyle::Fluid`).
    #[effect(measure, paint, semantics)]
    pub style: SliderStyle,
    /// Optional neutral anchor value within `[min, max]` for bidirectional fill (`None` = fill from
    /// `min`; maps to `UISliderTrackConfiguration.neutralValue` on iOS 26+).
    #[effect(paint)]
    pub neutral_value: Option<f32>,
    /// Number of evenly spaced track tick marks (`0` or `1` = none; `>= 2` renders ticks and maps
    /// to `UISliderTrackConfiguration.configuration(numberOfTicks:)` on iOS 26+).
    #[effect(paint, semantics)]
    pub tick_count: u16,
    /// Whether dragging/stepping snaps strictly to `tick_count` positions when `tick_count >= 2`
    /// (maps to `UISliderTrackConfiguration.allowsTickValuesOnly` on iOS 26+).
    #[effect(semantics)]
    pub snap_to_ticks: bool,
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

    /// Appends a [`SliderEvent::Stretch`] event carrying signed overscroll `stretch_px` in
    /// `payload[0]`.
    fn push_slider_stretch(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        stretch_px: f32,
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
        self.push_event(nativeview_abi::TableEventInput { table: Slider::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [encode_slider_value(value), 0, 0, 0, 0, 0] }, SliderEvent::Change, &[]);
    }

    #[inline]
    fn push_slider_commit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: f32,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: Slider::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [encode_slider_value(value), 0, 0, 0, 0, 0] }, SliderEvent::Commit, &[]);
    }

    #[inline]
    fn push_slider_stretch(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        stretch_px: f32,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: Slider::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [encode_slider_value(stretch_px), 0, 0, 0, 0, 0] }, SliderEvent::Stretch, &[]);
    }
}

const _: () = assert!(Slider::DESC.key.0 == Key64::of("nv.slider").0);
const _: () = assert!(Slider::DESC.fields.len() == 12);
const _: () = assert!(core::mem::size_of::<SliderEvent>() == 1);
const _: () = assert!(core::mem::size_of::<SliderStyle>() == 1);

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
            style: SliderStyle::Fluid,
            neutral_value: Some(50.0),
            tick_count: 5,
            snap_to_ticks: true,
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
        assert_eq!(def_row.style(), SliderStyle::Default);
        assert_eq!(def_row.neutral_value(), None);
        assert_eq!(def_row.tick_count(), 0);
        assert!(!def_row.snap_to_ticks());

        let row = store.try_row::<Slider>(n).expect("written slider row");
        assert_eq!(row.value(), 42.5);
        assert_eq!(row.min(), 10.0);
        assert_eq!(row.max(), 90.0);
        assert_eq!(row.step(), 2.5);
        assert!(row.disabled());
        assert!(row.vertical());
        assert_eq!(row.label(), "Gain");
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));
        assert_eq!(row.style(), SliderStyle::Fluid);
        assert_eq!(row.neutral_value(), Some(50.0));
        assert_eq!(row.tick_count(), 5);
        assert!(row.snap_to_ticks());

        let mut batch = EventBatchBuf::new();
        batch.push_slider_change(SurfaceId::ROOT, n, TimestampUs(10), 45.0);
        batch.push_slider_commit(SurfaceId::ROOT, n, TimestampUs(20), 47.5);
        batch.push_slider_stretch(SurfaceId::ROOT, n, TimestampUs(30), -6.5);
        let validated = batch.as_validated();
        assert_eq!(slider_event_value(&validated.get(0).unwrap()), Some((SliderEvent::Change, 45.0)));
        assert_eq!(slider_event_value(&validated.get(1).unwrap()), Some((SliderEvent::Commit, 47.5)));
        assert_eq!(
            slider_event_value(&validated.get(2).unwrap()),
            Some((SliderEvent::Stretch, -6.5))
        );
    }

    #[test]
    fn fluid_rubber_band_neutral_and_tick_math() {
        assert_eq!(rubber_band_stretch(0.0, 17.0), 0.0);
        assert_eq!(rubber_band_stretch(f32::NAN, 17.0), 0.0);
        assert_eq!(rubber_band_stretch(10.0, 0.0), 0.0);
        let pos = rubber_band_stretch(20.0, 17.0);
        let neg = rubber_band_stretch(-20.0, 17.0);
        assert!(pos > 0.0 && pos < 17.0);
        assert!((pos + neg).abs() < 1e-6);
        assert!(rubber_band_stretch(10_000.0, 17.0) < 17.0);

        assert!((fluid_track_thickness(7.0, 14.0, 0.0, 0.0) - 7.0).abs() < 1e-5);
        assert!((fluid_track_thickness(7.0, 14.0, 1.0, 0.0) - 14.0).abs() < 1e-5);
        assert!(fluid_track_thickness(7.0, 14.0, 1.0, 1.0) < 14.0);
        assert!((fluid_icon_nudge(-17.0, 17.0, 8.0) - (-8.0)).abs() < 1e-5);
        assert!((fluid_icon_nudge(17.0, 17.0, 8.0) - 8.0).abs() < 1e-5);

        assert_eq!(slider_neutral_fraction(None, -1.0, 1.0), None);
        assert_eq!(slider_neutral_fraction(Some(0.0), -1.0, 1.0), Some(0.5));
        assert_eq!(slider_fill_span(0.25, Some(0.5)), (0.25, 0.5));
        assert_eq!(slider_fill_span(0.75, Some(0.5)), (0.5, 0.75));
        assert_eq!(slider_fill_span(0.75, None), (0.0, 0.75));

        assert_eq!(slider_tick_fraction(0, 5), 0.0);
        assert_eq!(slider_tick_fraction(2, 5), 0.5);
        assert_eq!(slider_tick_fraction(4, 5), 1.0);
        assert_eq!(quantize_slider_ticks(37.0, 0.0, 100.0, 1.0, 5, true), 25.0);
        assert_eq!(quantize_slider_ticks(38.0, 0.0, 100.0, 1.0, 5, true), 50.0);
        assert_eq!(quantize_slider_ticks(37.0, 0.0, 100.0, 5.0, 5, false), 35.0);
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
