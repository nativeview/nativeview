//! Semantic native stepper primitive (`nv.stepper`), [`StepperEvent`] ABI, bounded/wrapping step
//! math, single-source default theme policy ([`policy::STEPPER_POLICY`]), and opt-in intrinsic
//! layout measurement (`StepperMeasureHook` behind `feature = "layout"`).
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_abi::{EventBatchBuf, SurfaceId, TimestampUs};
//! use nativeview_stepper::{
//!     Stepper, StepperEvent, StepperEventBufExt, StepperValue, step_stepper_value,
//!     stepper_event_value,
//! };
//! use nativeview_store::{ChangeSet, NodeId, NodeStore};
//!
//! let mut store = NodeStore::new();
//! let mut tx = store.tx();
//! let node = tx.create();
//! tx.set_children(NodeId::ROOT, &[node]);
//!
//! StepperValue {
//!     value: 2.0,
//!     min: 0.0,
//!     max: 10.0,
//!     step: 1.0,
//!     wraps: false,
//!     disabled: false,
//!     label: "Quantity".to_owned(),
//!     tint: None,
//! }
//! .write(&mut tx, node);
//! tx.edit::<Stepper>(node).listen(StepperEvent::Change);
//! tx.commit_into(&mut ChangeSet::default());
//!
//! let row = store.try_row::<Stepper>(node).expect("stepper row");
//! let next = step_stepper_value(row.value(), row.min(), row.max(), row.step(), row.wraps(), 1)
//!     .expect("stepped value");
//! assert_eq!(next, 3.0);
//!
//! let mut events = EventBatchBuf::new();
//! events.push_stepper_change(SurfaceId::ROOT, node, TimestampUs(100), next);
//! let validated = events.as_validated();
//! assert_eq!(
//!     stepper_event_value(&validated.get(0).unwrap()),
//!     Some((StepperEvent::Change, 3.0))
//! );
//! ```
//!
//! # Platform Support & Guides
//!
//! Host adapters cover macOS (`NSStepper`), iOS/visionOS (`UIStepper`), SwiftUI, Web/SSR, Skia,
//! Windows (Win32 + Direct2D), GTK4, Qt Widgets/Quick, Android Views, Jetpack Compose, Flutter,
//! and headless Rust tests. See `docs/index.mdx` for full guides, recipes, and platform details.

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
pub use layout_hooks::StepperMeasureHook;
pub use types::{
    StepperEvent, StepperPart, can_decrement, can_increment, clamp_stepper_value,
    decode_stepper_value, encode_stepper_value, normalize_stepper_bounds, normalize_stepper_step,
    resolve_stepper_nav_key, step_stepper_value,
};

/// Semantic native stepper node table (`nv.stepper`).
#[derive(NvTable)]
#[nv_table(
    name = "nv.stepper",
    storage = "sparse",
    flags = "publish",
    priority = 101,
    events = StepperEvent
)]
pub struct Stepper {
    /// Current stepper value within `[min, max]` (default `0.0`).
    #[effect(paint, semantics)]
    #[default(0.0)]
    pub value: f32,
    /// Minimum stepper bound (default `0.0`).
    #[effect(paint, semantics)]
    #[default(0.0)]
    pub min: f32,
    /// Maximum stepper bound (default `100.0`).
    #[effect(paint, semantics)]
    #[default(100.0)]
    pub max: f32,
    /// Increment/decrement step size (default `1.0`; non-positive falls back to `1.0`).
    #[effect(paint, semantics)]
    #[default(1.0)]
    pub step: f32,
    /// Whether stepping past `min` or `max` wraps to the opposite bound.
    #[effect(paint, semantics)]
    pub wraps: bool,
    /// Whether user interaction is disabled.
    #[effect(paint, semantics)]
    pub disabled: bool,
    /// Accessible fallback label attached directly to the stepper row.
    #[effect(paint, semantics)]
    pub label: Str,
    /// Optional custom accent tint color.
    #[effect(paint)]
    pub tint: Option<Rgba>,
}

/// Decodes a [`ValidatedEvent`] as `(StepperEvent, f32)` when it targets [`Stepper::KEY`] with a
/// finite encoded `f32` value in `payload[0]`.
#[inline]
pub fn stepper_event_value(ev: &ValidatedEvent<'_>) -> Option<(StepperEvent, f32)> {
    let kind = ev.as_event::<StepperEvent>(Stepper::KEY)?;
    let value = decode_stepper_value(ev.payload()[0])?;
    Some((kind, value))
}

/// Extension helpers for emitting [`StepperEvent`] records into an [`EventBatchBuf`].
pub trait StepperEventBufExt {
    /// Appends a [`StepperEvent::Change`] event carrying `value` in `payload[0]`.
    fn push_stepper_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: f32,
    );

    /// Appends a [`StepperEvent::Commit`] event carrying `value` in `payload[0]`.
    fn push_stepper_commit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: f32,
    );
}

impl StepperEventBufExt for EventBatchBuf {
    #[inline]
    fn push_stepper_change(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: f32,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: Stepper::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [encode_stepper_value(value), 0, 0, 0, 0, 0] }, StepperEvent::Change, &[]);
    }

    #[inline]
    fn push_stepper_commit(
        &mut self,
        surface: SurfaceId,
        node: NodeId,
        timestamp: TimestampUs,
        value: f32,
    ) {
        self.push_event(nativeview_abi::TableEventInput { table: Stepper::KEY, surface, node, timestamp, flags: EventFlags::EMPTY, payload: [encode_stepper_value(value), 0, 0, 0, 0, 0] }, StepperEvent::Commit, &[]);
    }
}

const _: () = assert!(Stepper::DESC.key.0 == Key64::of("nv.stepper").0);
const _: () = assert!(Stepper::DESC.fields.len() == 8);
const _: () = assert!(core::mem::size_of::<StepperEvent>() == 1);

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    pub struct IndexMdx;
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::{ChangeSet, NodeStore};

    #[test]
    fn stepper_table_defaults_roundtrip_and_events() {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let def_n = tx.create();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[def_n, n]);
        let _ = tx.edit::<Stepper>(def_n);
        StepperValue {
            value: 5.0,
            min: 1.0,
            max: 10.0,
            step: 0.5,
            wraps: true,
            disabled: true,
            label: "Copies".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.commit_into(&mut ChangeSet::default());

        let def_row = store.try_row::<Stepper>(def_n).expect("default stepper row");
        assert_eq!(def_row.value(), 0.0);
        assert_eq!(def_row.min(), 0.0);
        assert_eq!(def_row.max(), 100.0);
        assert_eq!(def_row.step(), 1.0);
        assert!(!def_row.wraps());
        assert!(!def_row.disabled());
        assert_eq!(def_row.label(), "");
        assert_eq!(def_row.tint(), None);

        let row = store.try_row::<Stepper>(n).expect("written stepper row");
        assert_eq!(row.value(), 5.0);
        assert_eq!(row.min(), 1.0);
        assert_eq!(row.max(), 10.0);
        assert_eq!(row.step(), 0.5);
        assert!(row.wraps());
        assert!(row.disabled());
        assert_eq!(row.label(), "Copies");
        assert_eq!(row.tint(), Some(Rgba::rgb(37, 99, 235)));

        let mut batch = EventBatchBuf::new();
        batch.push_stepper_change(SurfaceId::ROOT, n, TimestampUs(10), 5.5);
        batch.push_stepper_commit(SurfaceId::ROOT, n, TimestampUs(20), 6.0);
        batch.push_event(nativeview_abi::TableEventInput { table: Stepper::KEY, surface: SurfaceId::ROOT, node: n, timestamp: TimestampUs(30), flags: EventFlags::EMPTY, payload: [f32::NAN.to_bits(), 0, 0, 0, 0, 0] }, StepperEvent::Change, &[]);
        let validated = batch.as_validated();
        assert_eq!(
            stepper_event_value(&validated.get(0).unwrap()),
            Some((StepperEvent::Change, 5.5))
        );
        assert_eq!(
            stepper_event_value(&validated.get(1).unwrap()),
            Some((StepperEvent::Commit, 6.0))
        );
        assert_eq!(stepper_event_value(&validated.get(2).unwrap()), None);
    }

    #[test]
    fn stepper_math_clamping_wrapping_and_nav_keys_edge_cases() {
        assert_eq!(normalize_stepper_bounds(10.0, 2.0), (2.0, 10.0));
        assert_eq!(normalize_stepper_bounds(f32::NAN, 10.0), (0.0, 0.0));
        assert_eq!(clamp_stepper_value(15.0, 0.0, 10.0), 10.0);
        assert_eq!(clamp_stepper_value(-5.0, 0.0, 10.0), 0.0);
        assert_eq!(clamp_stepper_value(f32::NAN, 2.0, 10.0), 2.0);

        // Non-wrapping boundary returns None (zero spurious events).
        assert_eq!(step_stepper_value(0.0, 0.0, 10.0, 1.0, false, -1), None);
        assert_eq!(step_stepper_value(10.0, 0.0, 10.0, 1.0, false, 1), None);
        assert_eq!(step_stepper_value(9.5, 0.0, 10.0, 1.0, false, 1), Some(10.0));
        assert_eq!(step_stepper_value(5.0, 0.0, 10.0, 0.0, false, 1), Some(6.0));
        assert_eq!(step_stepper_value(5.0, 0.0, 10.0, 1.0, false, 0), None);
        assert_eq!(step_stepper_value(5.0, 5.0, 5.0, 1.0, true, 1), None);

        // Wrapping at boundaries.
        assert_eq!(step_stepper_value(10.0, 0.0, 10.0, 1.0, true, 1), Some(0.0));
        assert_eq!(step_stepper_value(0.0, 0.0, 10.0, 1.0, true, -1), Some(10.0));

        // Decimal grid stepping without drift or premature wrap:
        // 1) 0.0..=1.0, step=0.1, wraps=true: +1 ten times hits exact 1.0 then wraps to 0.0.
        let mut v = 0.0_f32;
        for _ in 0..10 {
            v = step_stepper_value(v, 0.0, 1.0, 0.1, true, 1).expect("step +0.1");
        }
        assert_eq!(v, 1.0);
        assert_eq!(step_stepper_value(v, 0.0, 1.0, 0.1, true, 1), Some(0.0));

        // 2) -1 ten times from 1.0 hits exact 0.0 then wraps to 1.0.
        let mut v_down = 1.0_f32;
        for _ in 0..10 {
            v_down = step_stepper_value(v_down, 0.0, 1.0, 0.1, true, -1).expect("step -0.1");
        }
        assert_eq!(v_down, 0.0);
        assert_eq!(step_stepper_value(v_down, 0.0, 1.0, 0.1, true, -1), Some(1.0));

        // 3) 0.1..=0.7, step=0.1, wraps=true from 0.6 hits exact 0.7 (no premature wrap to 0.1).
        assert_eq!(step_stepper_value(0.6, 0.1, 0.7, 0.1, true, 1), Some(0.7));
        assert_eq!(step_stepper_value(0.7, 0.1, 0.7, 0.1, true, 1), Some(0.1));

        // 4) step > max - min (0..=10, step=20, wraps=true): can_increment/can_decrement agree.
        assert!(can_increment(0.0, 0.0, 10.0, true, false));
        assert!(can_decrement(0.0, 0.0, 10.0, true, false));
        assert_eq!(step_stepper_value(0.0, 0.0, 10.0, 20.0, true, 1), Some(10.0));
        assert_eq!(step_stepper_value(10.0, 0.0, 10.0, 20.0, true, 1), Some(0.0));
        assert_eq!(step_stepper_value(0.0, 0.0, 10.0, 20.0, true, -1), Some(10.0));
        assert_eq!(step_stepper_value(10.0, 0.0, 10.0, 20.0, true, -1), Some(0.0));

        // Boundary enablement flags.
        assert!(!can_decrement(0.0, 0.0, 10.0, false, false));
        assert!(can_increment(0.0, 0.0, 10.0, false, false));
        assert!(can_decrement(10.0, 0.0, 10.0, false, false));
        assert!(!can_increment(10.0, 0.0, 10.0, false, false));
        assert!(can_decrement(0.0, 0.0, 10.0, true, false));
        assert!(can_increment(10.0, 0.0, 10.0, true, false));
        assert!(!can_decrement(5.0, 0.0, 10.0, true, true));
        assert!(!can_increment(5.0, 0.0, 10.0, true, true));

        // RTL-aware keyboard resolution.
        assert_eq!(resolve_stepper_nav_key("ArrowUp", 5.0, 0.0, 10.0, 1.0, false, false), Some(6.0));
        assert_eq!(resolve_stepper_nav_key("ArrowDown", 5.0, 0.0, 10.0, 1.0, false, false), Some(4.0));
        assert_eq!(resolve_stepper_nav_key("ArrowRight", 5.0, 0.0, 10.0, 1.0, false, false), Some(6.0));
        assert_eq!(resolve_stepper_nav_key("ArrowRight", 5.0, 0.0, 10.0, 1.0, false, true), Some(4.0));
        assert_eq!(resolve_stepper_nav_key("ArrowLeft", 5.0, 0.0, 10.0, 1.0, false, true), Some(6.0));
        assert_eq!(resolve_stepper_nav_key("Home", 5.0, 0.0, 10.0, 1.0, false, false), Some(0.0));
        assert_eq!(resolve_stepper_nav_key("End", 5.0, 0.0, 10.0, 1.0, false, false), Some(10.0));
        assert_eq!(resolve_stepper_nav_key("Home", 0.0, 0.0, 10.0, 1.0, false, false), None);
    }
}
