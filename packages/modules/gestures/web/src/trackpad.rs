//! Browser trackpad input turned into `Magnify` / `Rotate` sample streams (pure Rust, no DOM):
//!
//! - [`WheelPinch`]: Chrome, Edge and Firefox report a trackpad pinch as `wheel` events with
//!   `ctrlKey` set. There is no begin or end event, so the first event of a burst begins the
//!   stream and [`WHEEL_PINCH_IDLE_MS`] without one ends it (the Windows host does the same).
//! - [`SafariGesture`]: Safari reports a pinch as `gesturestart` / `gesturechange` /
//!   `gestureend` with a cumulative `scale` and clockwise `rotation` in degrees; each sample
//!   becomes a per-sample ratio / difference, and each kind begins on its first change.

use nativeview_abi::EventFlags;
use nativeview_abi::NvTrackpadPhase;
use nativeview_engine::ext::frame::TickDemand;

/// Idle gap that ends a ctrl+wheel pinch burst.
pub const WHEEL_PINCH_IDLE_MS: u64 = 150;
/// Pixels per `WheelEvent.DOM_DELTA_LINE` line.
pub const WHEEL_LINE_PX: f32 = 16.0;
/// Pixels per `WheelEvent.DOM_DELTA_PAGE` page.
pub const WHEEL_PAGE_PX: f32 = 800.0;

const MIN_SCALE: f32 = 1e-4;
const MAX_SCALE: f32 = 1e4;

/// A `wheel` `deltaY` in pixels, whatever its `deltaMode` (`0` pixel, `1` line, `2` page).
pub fn wheel_delta_px(delta_y: f64, delta_mode: u32) -> f32 {
    let unit = match delta_mode {
        1 => WHEEL_LINE_PX,
        2 => WHEEL_PAGE_PX,
        _ => 1.0,
    };
    delta_y as f32 * unit
}

/// The scale multiplier of one ctrl+wheel pinch sample: `exp(-deltaY * 0.01)` (scrolling up, a
/// negative `deltaY`, zooms in), clamped to `1e-4..=1e4`; `1.0` for a non-finite delta.
pub fn wheel_scale(delta_px: f32) -> f32 {
    if !delta_px.is_finite() {
        return 1.0;
    }
    (-delta_px * 0.01).exp().clamp(MIN_SCALE, MAX_SCALE)
}

/// Where and with which modifiers a trackpad stream last reported.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Focal {
    /// Surface x (logical px).
    pub x: f32,
    /// Surface y (logical px).
    pub y: f32,
    /// `MOD_*` flags.
    pub modifiers: EventFlags,
}

impl Focal {
    /// A focal point without modifiers.
    pub const ORIGIN: Self = Self {
        x: 0.0,
        y: 0.0,
        modifiers: EventFlags::EMPTY,
    };
}

/// One ctrl+wheel pinch burst (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelPinch {
    /// When the burst ends without another event (frame clock ms); `None` while idle.
    end_ms: Option<u64>,
    /// The last sample's focal point (the synthesized `Ended` repeats it).
    pub focal: Focal,
}

impl Default for WheelPinch {
    fn default() -> Self {
        Self {
            end_ms: None,
            focal: Focal::ORIGIN,
        }
    }
}

impl WheelPinch {
    /// A burst is running.
    #[inline]
    pub fn active(&self) -> bool {
        self.end_ms.is_some()
    }

    /// Records one wheel sample at `now_ms`, returning its phase (`Began` for the first sample
    /// of a burst, then `Changed`) and re-arming the idle end.
    pub fn push(&mut self, now_ms: u64, focal: Focal) -> NvTrackpadPhase {
        let phase = if self.active() {
            NvTrackpadPhase::Changed
        } else {
            NvTrackpadPhase::Began
        };
        self.end_ms = Some(now_ms + WHEEL_PINCH_IDLE_MS);
        self.focal = focal;
        phase
    }

    /// Whether the burst's idle end is due at `now_ms` (it then ends: the caller sends `Ended`).
    pub fn take_due(&mut self, now_ms: u64) -> bool {
        let due = self.end_ms.is_some_and(|end| now_ms >= end);
        if due {
            self.end_ms = None;
        }
        due
    }

    /// Ends the burst early (window blur, detach); `true` when one was running.
    pub fn cancel(&mut self) -> bool {
        self.end_ms.take().is_some()
    }

    /// The tick the idle end needs.
    pub fn demand(&self, now_ms: u64) -> TickDemand {
        match self.end_ms {
            None => TickDemand::Idle,
            Some(end) => {
                TickDemand::AfterMs(end.saturating_sub(now_ms).min(u64::from(u32::MAX)) as u32)
                    .normalize()
            }
        }
    }
}

/// One Safari `gesture*` sequence (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SafariGesture {
    active: bool,
    scale: f32,
    rotation_deg: f32,
    magnify_began: bool,
    rotate_began: bool,
    /// The last sample's focal point.
    pub focal: Focal,
}

impl Default for SafariGesture {
    fn default() -> Self {
        Self {
            active: false,
            scale: 1.0,
            rotation_deg: 0.0,
            magnify_began: false,
            rotate_began: false,
            focal: Focal::ORIGIN,
        }
    }
}

/// The samples one Safari event produces: `(phase, delta)` for `Magnify` (a ratio) and
/// `Rotate` (clockwise radians).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SafariSamples {
    /// The `Magnify` sample.
    pub magnify: Option<(NvTrackpadPhase, f32)>,
    /// The `Rotate` sample.
    pub rotate: Option<(NvTrackpadPhase, f32)>,
}

impl SafariGesture {
    /// A sequence is running (it started over a pinch or rotation node).
    #[inline]
    pub fn active(&self) -> bool {
        self.active
    }

    /// `gesturestart`: a new sequence from `scale` 1 and `rotation` 0.
    pub fn start(&mut self, focal: Focal) {
        *self = Self {
            active: true,
            focal,
            ..Self::default()
        };
    }

    /// `gesturechange` with the cumulative `scale` and `rotation` (degrees, clockwise).
    pub fn change(&mut self, scale: f32, rotation_deg: f32, focal: Focal) -> SafariSamples {
        let mut out = SafariSamples::default();
        if !self.active {
            return out;
        }
        self.focal = focal;
        if scale.is_finite() && scale > 0.0 {
            let ratio = (scale / self.scale).clamp(MIN_SCALE, MAX_SCALE);
            self.scale = scale;
            if (ratio - 1.0).abs() > f32::EPSILON {
                out.magnify = Some((step(&mut self.magnify_began), ratio));
            }
        }
        if rotation_deg.is_finite() {
            let delta = (rotation_deg - self.rotation_deg).to_radians();
            self.rotation_deg = rotation_deg;
            if delta.abs() > f32::EPSILON {
                out.rotate = Some((step(&mut self.rotate_began), delta));
            }
        }
        out
    }

    /// `gestureend` (`Ended`) or a cancellation (`Cancelled`): terminates the kinds that began.
    pub fn finish(&mut self, phase: NvTrackpadPhase) -> SafariSamples {
        let out = SafariSamples {
            magnify: self.magnify_began.then_some((phase, 1.0)),
            rotate: self.rotate_began.then_some((phase, 0.0)),
        };
        let focal = self.focal;
        *self = Self {
            focal,
            ..Self::default()
        };
        out
    }
}

/// `Began` the first time, `Changed` after.
fn step(began: &mut bool) -> NvTrackpadPhase {
    if std::mem::replace(began, true) {
        NvTrackpadPhase::Changed
    } else {
        NvTrackpadPhase::Began
    }
}
