//! Gesture-driven physics: `DragController` (axes, rubber band and its inverse, bounce-back
//! velocity, snap-point projection, momentum into bounds, reduced motion), `PanEvent` dispatch,
//! the `.drag(..)` modifier on a live `ReactiveSurface` + gesture engine, and edge-swipe
//! shared-element scrubbing through `ProjectionEngine`.

mod contacts;
mod edge_swipe;
mod fixture;
mod physics;
mod pinch_and_controls;
mod view;

use nativeview_abi::{EventFlags, NvGesturePhase, TimestampUs};
use nativeview_gestures::{GestureCommon, PanEvent};
use nativeview_motion::MotionValues;

/// Ticks `values` at 120 Hz until idle (bounded); returns the frames it took.
pub fn settle(values: MotionValues) -> usize {
    let frames = (1..=20_000).find(|_| !values.tick(1.0 / 120.0));
    frames.expect("values never settled")
}

pub fn common(phase: NvGesturePhase, x: f32, y: f32, ms: u64) -> GestureCommon {
    GestureCommon {
        phase,
        x,
        y,
        pointer_count: 1,
        modifiers: EventFlags::EMPTY,
        timestamp: TimestampUs(ms * 1_000),
    }
}

pub fn pan(phase: NvGesturePhase, t: [f32; 2], v: [f32; 2]) -> PanEvent {
    PanEvent {
        common: common(phase, 0.0, 0.0, 0),
        translation_x: t[0],
        translation_y: t[1],
        delta_x: 0.0,
        delta_y: 0.0,
        velocity_x: v[0],
        velocity_y: v[1],
    }
}
