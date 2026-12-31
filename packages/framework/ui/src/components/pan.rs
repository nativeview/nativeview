//! Zero-allocation primary-pointer pan helper ([`PanNodeExt::on_pan`]) backed by the shared
//! [`VelocityTracker`].
//!
//! Eliminates per-component `PointerDown` / `PointerMove` / `PointerUp` / `PointerCancel` /
//! `LostPointerCapture` boilerplate across `Slider`, `RangeSlider`, `SplitPane`, `BottomSheet`,
//! and custom draggable controls while preserving button-0 guards, pointer-ID isolation,
//! capture-loss cancellation, `TARGET_LOCAL_NORM` forwarding, and OS event-clock velocity.

use std::rc::Rc;

use nativeview_abi::{InteractionEvent, NV_POINTER_TYPE_TOUCH};
use nativeview_physics::{VelocityTracker, VelocityTrackerConfig};
use nativeview_reactive::StoredValue;
use nativeview_tables::tables::Interaction;
use nativeview_view::{LeafNode, Modifier, Node, TypedEventModifier};

/// Lifecycle phase of a primary-pointer pan gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanPhase {
    /// Primary button (`0`) pressed on the node.
    Start,
    /// Active pointer moved while captured or while primary button remains held.
    Move,
    /// Primary button released normally; [`PanEvent::vx`] / [`PanEvent::vy`] hold release velocity.
    End,
    /// Pointer cancelled, capture lost mid-drag, or primary button released outside the surface.
    Cancel,
}

/// Snapshot delivered to [`PanNodeExt::on_pan`] callbacks (plain `Copy`, zero heap allocations).
#[derive(Debug, Clone, Copy)]
pub struct PanEvent {
    /// Current lifecycle phase of the pan gesture.
    pub phase: PanPhase,
    /// Current horizontal pointer coordinate in logical surface pixels.
    pub x: f32,
    /// Current vertical pointer coordinate in logical surface pixels.
    pub y: f32,
    /// Horizontal coordinate where the pan began.
    pub start_x: f32,
    /// Vertical coordinate where the pan began.
    pub start_y: f32,
    /// Incremental horizontal delta since the previous sample (`0.0` on [`PanPhase::Start`]).
    pub dx: f32,
    /// Incremental vertical delta since the previous sample (`0.0` on [`PanPhase::Start`]).
    pub dy: f32,
    /// Total horizontal displacement from the start point (`x - start_x`).
    pub total_dx: f32,
    /// Total vertical displacement from the start point (`y - start_y`).
    pub total_dy: f32,
    /// Peak absolute horizontal displacement reached during the gesture (for click suppression).
    pub max_abs_dx: f32,
    /// Peak absolute vertical displacement reached during the gesture (for click suppression).
    pub max_abs_dy: f32,
    /// Smoothed horizontal pointer velocity (`px/s`, `0.0` on `Start` and `Cancel`).
    pub vx: f32,
    /// Smoothed vertical pointer velocity (`px/s`, `0.0` on `Start` and `Cancel`).
    pub vy: f32,
    /// Capture-owner target-local normalized horizontal coordinate when `TARGET_LOCAL_NORM` is set.
    pub norm_x: Option<f32>,
    /// Capture-owner target-local normalized vertical coordinate when `TARGET_LOCAL_NORM` is set.
    pub norm_y: Option<f32>,
    /// Pointer ID owning this pan gesture.
    pub pointer_id: u32,
    /// Whether the Alt/Option modifier key was held on this pointer sample.
    pub alt: bool,
}

#[derive(Clone, Copy)]
struct PanState {
    active: bool,
    /// The handler knows of the pan.
    has_begun: bool,
    pointer_id: u32,
    start_x: f32,
    start_y: f32,
    last_x: f32,
    last_y: f32,
    max_abs_dx: f32,
    max_abs_dy: f32,
    vx: VelocityTracker,
    vy: VelocityTracker,
}

impl Default for PanState {
    fn default() -> Self {
        Self {
            active: false,
            has_begun: false,
            pointer_id: 0,
            start_x: 0.0,
            start_y: 0.0,
            last_x: 0.0,
            last_y: 0.0,
            max_abs_dx: 0.0,
            max_abs_dy: 0.0,
            vx: VelocityTracker::new(VelocityTrackerConfig::DRAG),
            vy: VelocityTracker::new(VelocityTrackerConfig::DRAG),
        }
    }
}

#[inline]
fn sample_ms(ev_ts_us: u64) -> u64 {
    if ev_ts_us != 0 {
        ev_ts_us / 1_000
    } else {
        nativeview_timer::now_ms().max(0.0) as u64
    }
}

/// Extension adding [`Self::on_pan`] to [`Node`] and [`LeafNode`].
pub trait PanNodeExt {
    /// Attaches a unified primary-pointer pan gesture listener (`PointerDown` / `PointerMove` /
    /// `PointerUp` / `PointerCancel` / `LostPointerCapture`) backed by [`VelocityTrackerConfig::DRAG`].
    ///
    /// Pair with `.capture_on_primary_down()` in the node's style when the drag should stay
    /// captured past the node's bounds.
    fn on_pan(self, handler: impl Fn(PanEvent) + 'static) -> Self;

    /// Like [`Self::on_pan`], for a node with content that scrolls and that people click.
    ///
    /// `starts` runs when a pointer goes down, with whether it is a finger, and says if a pan can start there. For a
    /// finger that needs `TouchAction::NONE` where it is, or the content scrolls. The pan starts once the pointer has
    /// moved [`PAN_SLOP_PX`]. From then on the node keeps it, also outside of its bounds. Until then a click stays a
    /// click on what is under the pointer.
    fn on_pan_in_scroller(
        self,
        starts: impl Fn(bool) -> bool + 'static,
        handler: impl Fn(PanEvent) + 'static,
    ) -> Self;
}

/// Builds a composable [`Modifier`] attaching the unified primary-pointer pan gesture listeners
/// (`PointerDown` / `PointerMove` / `PointerUp` / `PointerCancel` / `LostPointerCapture`), usable
/// inside conditional [`Node::when`] / [`LeafNode::when`] blocks.
pub fn pan_modifier(handler: impl Fn(PanEvent) + 'static) -> impl Modifier {
    pan_with(PanStart::OnDown, handler)
}

/// Builds a [`Modifier`] for a pan sideways on a node that people also click and scroll up and down, like a toast or a
/// row.
///
/// The pan starts once the pointer has moved [`PAN_SLOP_PX`], and only if it moved more sideways than up or down.
/// Otherwise the gesture belongs to the scroller, until the next pointer goes down. Pair it with `TouchAction::PAN_Y`,
/// so that the browser leaves sideways movement to the node.
pub fn sideways_pan_modifier(handler: impl Fn(PanEvent) + 'static) -> impl Modifier {
    pan_with(PanStart::Sideways, handler)
}

/// How far a pointer moves before [`PanNodeExt::on_pan_in_scroller`] takes it as a pan and not as a click.
pub const PAN_SLOP_PX: f32 = 4.0;

/// Says whether a pan can start where a pointer went down, which is a finger or not.
type Starts = Box<dyn Fn(bool) -> bool>;

/// What begins a pan.
enum PanStart {
    /// The pointer going down.
    OnDown,
    /// Moving [`PAN_SLOP_PX`] from a place that allows it.
    InScroller(Starts),
    /// Moving [`PAN_SLOP_PX`], more sideways than up or down.
    Sideways,
}

fn pan_with(start: PanStart, handler: impl Fn(PanEvent) + 'static) -> impl Modifier {
    let is_sideways = matches!(start, PanStart::Sideways);
    let state = StoredValue::new(PanState::default());
    let cb: Rc<dyn Fn(PanEvent)> = Rc::new(handler);
    let cb_move = Rc::clone(&cb);
    let cb_up = Rc::clone(&cb);
    let cb_cancel = Rc::clone(&cb);
    let cb_lost = Rc::clone(&cb);

    let down = TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.pointer_button() != 0 || state.try_with(|pan| pan.active).unwrap_or(true) {
                return;
            }
            if let PanStart::InScroller(starts) = &start
                && !starts(ev.pointer_type() == NV_POINTER_TYPE_TOUCH)
            {
                return;
            }
            let (x, y) = (ev.x(), ev.y());
            let now_ms = sample_ms(ev.timestamp().0);
            let mut vx = VelocityTracker::new(VelocityTrackerConfig::DRAG);
            let mut vy = VelocityTracker::new(VelocityTrackerConfig::DRAG);
            vx.start(now_ms);
            vy.start(now_ms);
            let pid = ev.pointer_id();
            let has_begun = matches!(start, PanStart::OnDown);
            let _ = state.try_set(PanState {
                active: true,
                has_begun,
                pointer_id: pid,
                start_x: x,
                start_y: y,
                last_x: x,
                last_y: y,
                max_abs_dx: 0.0,
                max_abs_dy: 0.0,
                vx,
                vy,
            });
            if !has_begun {
                return;
            }
            cb(PanEvent {
                phase: PanPhase::Start,
                x,
                y,
                start_x: x,
                start_y: y,
                dx: 0.0,
                dy: 0.0,
                total_dx: 0.0,
                total_dy: 0.0,
                max_abs_dx: 0.0,
                max_abs_dy: 0.0,
                vx: 0.0,
                vy: 0.0,
                norm_x: ev.target_norm_x(),
                norm_y: ev.target_norm_y(),
                pointer_id: pid,
                alt: ev.alt(),
            });
        }),
    };
    let mov = TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerMove,
        listener: Rc::new(move |cx| {
            let Ok(cur) = state.try_with(|pan| *pan) else {
                return;
            };
            if !cur.active {
                return;
            }
            let ev = cx.event();
            if ev.pointer_id() != cur.pointer_id {
                return;
            }
            if !ev.is_capture() && (ev.pointer_buttons() & 1) == 0 {
                let _ = state.try_set(PanState::default());
                if !cur.has_begun {
                    return;
                }
                cb_move(PanEvent {
                    phase: PanPhase::Cancel,
                    x: cur.last_x,
                    y: cur.last_y,
                    start_x: cur.start_x,
                    start_y: cur.start_y,
                    dx: 0.0,
                    dy: 0.0,
                    total_dx: cur.last_x - cur.start_x,
                    total_dy: cur.last_y - cur.start_y,
                    max_abs_dx: cur.max_abs_dx,
                    max_abs_dy: cur.max_abs_dy,
                    vx: 0.0,
                    vy: 0.0,
                    norm_x: ev.target_norm_x(),
                    norm_y: ev.target_norm_y(),
                    pointer_id: cur.pointer_id,
                    alt: ev.alt(),
                });
                return;
            }
            let (x, y) = (ev.x(), ev.y());
            let dx = x - cur.last_x;
            let dy = y - cur.last_y;
            let total_dx = x - cur.start_x;
            let total_dy = y - cur.start_y;
            let max_abs_dx = cur.max_abs_dx.max(total_dx.abs());
            let max_abs_dy = cur.max_abs_dy.max(total_dy.abs());
            if !cur.has_begun {
                if max_abs_dx.max(max_abs_dy) < PAN_SLOP_PX {
                    return;
                }
                if is_sideways && total_dy.abs() >= total_dx.abs() {
                    let _ = state.try_set(PanState::default());
                    return;
                }
                let start_alt = ev.alt();
                let _is_new = cx.set_pointer_capture(cx.current_target());
                cb_move(PanEvent {
                    phase: PanPhase::Start,
                    x: cur.start_x,
                    y: cur.start_y,
                    start_x: cur.start_x,
                    start_y: cur.start_y,
                    dx: 0.0,
                    dy: 0.0,
                    total_dx: 0.0,
                    total_dy: 0.0,
                    max_abs_dx: 0.0,
                    max_abs_dy: 0.0,
                    vx: 0.0,
                    vy: 0.0,
                    norm_x: None,
                    norm_y: None,
                    pointer_id: cur.pointer_id,
                    alt: start_alt,
                });
            }
            let ev = cx.event();
            // Until the node has the pointer, the event tells the place within what is under it.
            let is_on_node = cur.has_begun || (ev.is_capture() && ev.node() == cx.current_target());
            let now_ms = sample_ms(ev.timestamp().0);
            let mut vx = cur.vx;
            let mut vy = cur.vy;
            if dx.abs() > 1e-3 {
                vx.record_at(dx, now_ms);
            }
            if dy.abs() > 1e-3 {
                vy.record_at(dy, now_ms);
            }
            let vel_x = vx.velocity_at(now_ms);
            let vel_y = vy.velocity_at(now_ms);
            let _ = state.try_set(PanState {
                active: true,
                has_begun: true,
                pointer_id: cur.pointer_id,
                start_x: cur.start_x,
                start_y: cur.start_y,
                last_x: x,
                last_y: y,
                max_abs_dx,
                max_abs_dy,
                vx,
                vy,
            });
            cb_move(PanEvent {
                phase: PanPhase::Move,
                x,
                y,
                start_x: cur.start_x,
                start_y: cur.start_y,
                dx,
                dy,
                total_dx,
                total_dy,
                max_abs_dx,
                max_abs_dy,
                vx: vel_x,
                vy: vel_y,
                norm_x: ev.target_norm_x().filter(|_| is_on_node),
                norm_y: ev.target_norm_y().filter(|_| is_on_node),
                pointer_id: cur.pointer_id,
                alt: ev.alt(),
            });
        }),
    };
    let up = TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerUp,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.pointer_button() != 0 {
                return;
            }
            let Ok(cur) = state.try_with(|pan| *pan) else {
                return;
            };
            if !cur.active || ev.pointer_id() != cur.pointer_id {
                return;
            }
            let _ = state.try_set(PanState::default());
            if !cur.has_begun {
                return;
            }
            let now_ms = sample_ms(ev.timestamp().0);
            let (x, y) = (ev.x(), ev.y());
            let total_dx = x - cur.start_x;
            let total_dy = y - cur.start_y;
            cb_up(PanEvent {
                phase: PanPhase::End,
                x,
                y,
                start_x: cur.start_x,
                start_y: cur.start_y,
                dx: x - cur.last_x,
                dy: y - cur.last_y,
                total_dx,
                total_dy,
                max_abs_dx: cur.max_abs_dx.max(total_dx.abs()),
                max_abs_dy: cur.max_abs_dy.max(total_dy.abs()),
                vx: cur.vx.velocity_at(now_ms),
                vy: cur.vy.velocity_at(now_ms),
                norm_x: ev.target_norm_x(),
                norm_y: ev.target_norm_y(),
                pointer_id: cur.pointer_id,
                alt: ev.alt(),
            });
        }),
    };
    let cancel = TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerCancel,
        listener: Rc::new(move |cx| {
            let Ok(cur) = state.try_with(|pan| *pan) else {
                return;
            };
            if !cur.active || cx.event().pointer_id() != cur.pointer_id {
                return;
            }
            let _ = state.try_set(PanState::default());
            if !cur.has_begun {
                return;
            }
            cb_cancel(PanEvent {
                phase: PanPhase::Cancel,
                x: cur.last_x,
                y: cur.last_y,
                start_x: cur.start_x,
                start_y: cur.start_y,
                dx: 0.0,
                dy: 0.0,
                total_dx: cur.last_x - cur.start_x,
                total_dy: cur.last_y - cur.start_y,
                max_abs_dx: cur.max_abs_dx,
                max_abs_dy: cur.max_abs_dy,
                vx: 0.0,
                vy: 0.0,
                norm_x: cx.event().target_norm_x(),
                norm_y: cx.event().target_norm_y(),
                pointer_id: cur.pointer_id,
                alt: cx.event().alt(),
            });
        }),
    };
    let lost = TypedEventModifier::<Interaction> {
        event: InteractionEvent::LostPointerCapture,
        listener: Rc::new(move |cx| {
            let Ok(cur) = state.try_with(|pan| *pan) else {
                return;
            };
            if !cur.active || cx.event().pointer_id() != cur.pointer_id {
                return;
            }
            let _ = state.try_set(PanState::default());
            if !cur.has_begun {
                return;
            }
            cb_lost(PanEvent {
                phase: PanPhase::Cancel,
                x: cur.last_x,
                y: cur.last_y,
                start_x: cur.start_x,
                start_y: cur.start_y,
                dx: 0.0,
                dy: 0.0,
                total_dx: cur.last_x - cur.start_x,
                total_dy: cur.last_y - cur.start_y,
                max_abs_dx: cur.max_abs_dx,
                max_abs_dy: cur.max_abs_dy,
                vx: 0.0,
                vy: 0.0,
                norm_x: None,
                norm_y: None,
                pointer_id: cur.pointer_id,
                alt: false,
            });
        }),
    };
    ((down, mov), (up, cancel, lost))
}

#[nativeview_view::origins(callers)]
impl PanNodeExt for Node {
    #[inline]
    fn on_pan(self, handler: impl Fn(PanEvent) + 'static) -> Self {
        self.with(pan_modifier(handler))
    }

    #[inline]
    fn on_pan_in_scroller(
        self,
        starts: impl Fn(bool) -> bool + 'static,
        handler: impl Fn(PanEvent) + 'static,
    ) -> Self {
        self.with(pan_with(PanStart::InScroller(Box::new(starts)), handler))
    }
}

#[nativeview_view::origins(callers)]
impl PanNodeExt for LeafNode {
    #[inline]
    fn on_pan(self, handler: impl Fn(PanEvent) + 'static) -> Self {
        self.with(pan_modifier(handler))
    }

    #[inline]
    fn on_pan_in_scroller(
        self,
        starts: impl Fn(bool) -> bool + 'static,
        handler: impl Fn(PanEvent) + 'static,
    ) -> Self {
        self.with(pan_with(PanStart::InScroller(Box::new(starts)), handler))
    }
}
