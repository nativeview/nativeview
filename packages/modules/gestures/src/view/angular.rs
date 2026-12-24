//! `view!` integration for [`AngularDrag`]: attaches pointer capture (`PointerCaptureMode::OnPrimaryDown`),
//! `TouchAction::NONE` (preventing parent scroll hijacking on Web/iOS/Android/Flutter),
//! visual-box-local coordinate resolution (`TARGET_LOCAL_NORM` with `LayoutRect` fallback), and
//! VSync-locked `ViewFrameTick` stepping for zero-timer inertial coasting and detent settling.

use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, LayoutEvent, SurfaceId, ValidatedEvent, xxh64};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_reactive::{
    ScopeId, catch_boundary_panic, current_scope_id, in_scope, is_scope_alive, is_scope_faulted,
    on_node_cleanup_in_scope, throw_error,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{Interaction, Layout, PointerCaptureMode, TouchAction};
use nativeview_view::{
    EventCx, LeafNode, Modifier, MountCx, Node, TypedEventModifier, ViewFrameTick, with_mount_cx,
};

use crate::angular::{AngularDrag, AngularDragConfig, AngularDragSample};

const ANGULAR_TICK_KEY: u64 = xxh64(b"nv.gesture.angular.tick", 0);

/// Reactive / imperative handle to a mounted [`AngularDrag`] instance.
#[derive(Clone)]
pub struct AngularDragHandle {
    inner: Rc<RefCell<AngularSlot>>,
}

impl AngularDragHandle {
    /// Returns the latest [`AngularDragSample`] snapshot.
    pub fn sample(&self) -> AngularDragSample {
        self.inner.borrow().drag.sample()
    }

    /// Programmatically sets the angle (e.g. keyboard stepping or controlled value sync) and
    /// cancels any running inertial coast/spring without firing the callback.
    pub fn set_angle(&self, angle_rad: f32) -> AngularDragSample {
        self.inner.borrow_mut().drag.set_angle(angle_rad)
    }

    /// Updates the [`AngularDragConfig`] in place.
    pub fn set_config(&self, config: AngularDragConfig) {
        self.inner.borrow_mut().drag.set_config(config);
    }

    /// Updates `prefers-reduced-motion` behavior in place.
    pub fn set_reduced_motion(&self, reduced: bool) {
        self.inner.borrow_mut().drag.set_reduced_motion(reduced);
    }

    /// Enables or disables pointer interaction (e.g. disabled dial).
    pub fn set_disabled(&self, disabled: bool) {
        let mut slot = self.inner.borrow_mut();
        slot.disabled = disabled;
        if disabled {
            slot.active_pointer = None;
            let _ = slot.drag.pointer_cancel();
        }
    }

    /// Updates the fallback box size `(width, height)` used before the first `LayoutEvent::Layout`.
    pub fn set_fallback_size(&self, width: f32, height: f32) {
        let mut slot = self.inner.borrow_mut();
        if width.is_finite() && width > 0.0 && height.is_finite() && height > 0.0 {
            slot.fallback_size = (width, height);
        }
    }

    /// Configures optional click-to-jump behavior with a reference angle (e.g. arc midpoint).
    pub fn set_jump_reference(&self, reference_rad: Option<f32>) {
        self.inner.borrow_mut().jump_reference_rad = reference_rad;
    }

    /// Runs a frame step manually (primarily for deterministic unit tests without a frame clock).
    pub fn step(&self, dt_s: f32) -> AngularDragSample {
        self.inner.borrow_mut().drag.step(dt_s)
    }
}

struct AngularSlot {
    id: u32,
    scope: ScopeId,
    drag: AngularDrag,
    active_pointer: Option<u32>,
    disabled: bool,
    rect: Option<(f32, f32, f32, f32)>,
    fallback_size: (f32, f32),
    jump_reference_rad: Option<f32>,
    last_tick_ms: Option<u64>,
    on_sample: Rc<dyn Fn(AngularDragSample)>,
}

impl AngularSlot {
    #[inline]
    fn box_size(&self) -> (f32, f32) {
        if let Some((_, _, w, h)) = self.rect
            && w > 0.0
            && h > 0.0
        {
            (w, h)
        } else {
            self.fallback_size
        }
    }

    #[inline]
    fn local_coords(&self, ev: &ValidatedEvent<'_>) -> (f32, f32, f32, f32) {
        let (w, h) = self.box_size();
        if let (Some(nx), Some(ny)) = (ev.target_norm_x(), ev.target_norm_y())
            && w > 0.0
            && h > 0.0
        {
            return (nx * w, ny * h, w, h);
        }
        let (rx, ry) = self.rect.map_or((0.0, 0.0), |(x, y, _, _)| (x, y));
        (ev.x() - rx, ev.y() - ry, w, h)
    }
}

#[derive(Default)]
struct AngularTickRegistry {
    next_id: u32,
    slots: Vec<Rc<RefCell<AngularSlot>>>,
}

#[derive(Default)]
struct SurfaceAngularTicks {
    inner: RefCell<AngularTickRegistry>,
}

struct AngularFrameTicker(Rc<SurfaceAngularTicks>);

fn invoke_in_scope(scope: ScopeId, f: impl FnOnce()) {
    if !is_scope_alive(scope) || is_scope_faulted(scope) {
        return;
    }
    if let Err(e) = catch_boundary_panic(|| in_scope(scope, f)) {
        in_scope(scope, || throw_error(e));
    }
}

impl ViewFrameTick for AngularFrameTicker {
    fn tick(&mut self, _store: &NodeStore, _surface: SurfaceId, now_ms: u64) -> bool {
        let snapshot: Vec<Rc<RefCell<AngularSlot>>> = self.0.inner.borrow().slots.clone();
        let mut ran = false;
        for slot_rc in snapshot {
            let emitted = {
                let mut slot = slot_rc.borrow_mut();
                if !slot.drag.is_animating() {
                    slot.last_tick_ms = None;
                    None
                } else {
                    let prev_ms = slot.last_tick_ms.replace(now_ms);
                    let dt_ms = prev_ms.map_or(16, |p| now_ms.saturating_sub(p)).clamp(1, 100);
                    let dt_s = (dt_ms as f32) * 0.001;
                    let sample = slot.drag.step(dt_s);
                    if !sample.animating {
                        slot.last_tick_ms = None;
                    }
                    Some((slot.scope, Rc::clone(&slot.on_sample), sample))
                }
            };
            if let Some((scope, cb, sample)) = emitted {
                ran = true;
                invoke_in_scope(scope, || cb(sample));
            }
        }
        ran
    }

    fn demand(&self, _now_ms: u64) -> TickDemand {
        let inner = self.0.inner.borrow();
        if inner.slots.iter().any(|s| s.borrow().drag.is_animating()) {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }
}

/// View modifier attaching single-pointer [`AngularDrag`] tracking, pointer capture,
/// `TouchAction::NONE`, and VSync frame-clock coasting/settling to a node.
pub struct AngularDragModifier {
    config: AngularDragConfig,
    initial_angle_rad: f32,
    fallback_size: (f32, f32),
    jump_reference_rad: Option<f32>,
    disabled: bool,
    on_sample: Rc<dyn Fn(AngularDragSample)>,
    on_mount: Option<Box<dyn FnOnce(AngularDragHandle)>>,
}

impl AngularDragModifier {
    /// Creates an [`AngularDragModifier`] with `config` and sample callback `on_sample`.
    pub fn new(
        config: AngularDragConfig,
        on_sample: impl Fn(AngularDragSample) + 'static,
    ) -> Self {
        Self {
            config,
            initial_angle_rad: 0.0,
            fallback_size: (160.0, 160.0),
            jump_reference_rad: None,
            disabled: false,
            on_sample: Rc::new(on_sample),
            on_mount: None,
        }
    }

    /// Sets the initial unwrapped angle (radians).
    #[must_use]
    pub fn initial_angle_rad(mut self, angle_rad: f32) -> Self {
        self.initial_angle_rad = angle_rad;
        self
    }

    /// Sets the fallback box size `(width, height)` before the first `LayoutEvent::Layout`.
    #[must_use]
    pub fn fallback_size(mut self, width: f32, height: f32) -> Self {
        self.fallback_size = (width, height);
        self
    }

    /// Enables track-click jumping toward the equivalent angle nearest to `reference_rad`.
    #[must_use]
    pub fn jump_reference_rad(mut self, reference_rad: Option<f32>) -> Self {
        self.jump_reference_rad = reference_rad;
        self
    }

    /// Sets initial disabled state.
    #[must_use]
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Receives the mounted [`AngularDragHandle`] when this modifier attaches to a node.
    #[must_use]
    pub fn on_handle(mut self, f: impl FnOnce(AngularDragHandle) + 'static) -> Self {
        self.on_mount = Some(Box::new(f));
        self
    }
}

#[inline]
fn event_ms(ev: &ValidatedEvent<'_>) -> u64 {
    ev.timestamp().0 / 1_000
}

impl Modifier for AngularDragModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let scope = current_scope_id();

        // Ensure pointer capture and touch-action: none so parent scroll containers never hijack
        // circular drags on Web, iOS, Android, or Flutter.
        cx.tx()
            .edit::<Interaction>(node)
            .capture_mode(if self.disabled {
                PointerCaptureMode::None
            } else {
                PointerCaptureMode::OnPrimaryDown
            })
            .touch_action(TouchAction::NONE);

        let registry = cx.surface_state(ANGULAR_TICK_KEY, SurfaceAngularTicks::default);
        let slot_id = registry.as_ref().map_or(0, |r| {
            let mut inner = r.inner.borrow_mut();
            inner.next_id = inner.next_id.wrapping_add(1);
            inner.next_id
        });

        let slot = Rc::new(RefCell::new(AngularSlot {
            id: slot_id,
            scope,
            drag: AngularDrag::with_angle(self.config, self.initial_angle_rad),
            active_pointer: None,
            disabled: self.disabled,
            rect: None,
            fallback_size: self.fallback_size,
            jump_reference_rad: self.jump_reference_rad,
            last_tick_ms: None,
            on_sample: Rc::clone(&self.on_sample),
        }));

        if let Some(reg) = registry.as_ref() {
            reg.inner.borrow_mut().slots.push(Rc::clone(&slot));
            let reg_tick = Rc::clone(reg);
            cx.ensure_frame_tick(ANGULAR_TICK_KEY, move || {
                Box::new(AngularFrameTicker(reg_tick))
            });
            let reg_clean = Rc::clone(reg);
            on_node_cleanup_in_scope(scope, scope, move |payload, _| {
                reg_clean
                    .inner
                    .borrow_mut()
                    .slots
                    .retain(|s| s.borrow().id != slot_id);
                let _ = with_mount_cx(payload, |_| {});
            });
        }

        if let Some(on_mount) = self.on_mount {
            on_mount(AngularDragHandle {
                inner: Rc::clone(&slot),
            });
        }

        // Observe node layout rect for accurate local-coordinate fallback and box dimensions.
        let slot_layout = Rc::clone(&slot);
        TypedEventModifier::<Layout> {
            event: LayoutEvent::Layout,
            listener: Rc::new(move |ecx: &mut EventCx<'_, ValidatedEvent<'_>>| {
                let ev = ecx.event();
                let (x, y, w, h) = (ev.x(), ev.y(), ev.width(), ev.height());
                if x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
                    slot_layout.borrow_mut().rect = Some((x, y, w, h));
                }
            }),
        }
        .apply(cx, node);

        let slot_down = Rc::clone(&slot);
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerDown,
            listener: Rc::new(move |ecx: &mut EventCx<'_, ValidatedEvent<'_>>| {
                let ev = ecx.event();
                if ev.pointer_button() != 0 {
                    return;
                }
                let emitted = {
                    let mut s = slot_down.borrow_mut();
                    if s.disabled || s.active_pointer.is_some() {
                        return;
                    }
                    s.active_pointer = Some(ev.pointer_id());
                    s.last_tick_ms = None;
                    let (lx, ly, w, h) = s.local_coords(ev);
                    let ms = event_ms(ev);
                    let sample = match s.jump_reference_rad {
                        Some(ref_rad) => s.drag.pointer_down_jump(lx, ly, w, h, ref_rad, ms),
                        None => s.drag.pointer_down(lx, ly, w, h, ms),
                    };
                    (Rc::clone(&s.on_sample), sample)
                };
                let _ = ecx.set_pointer_capture(ecx.current_target());
                (emitted.0)(emitted.1);
            }),
        }
        .apply(cx, node);

        let slot_move = Rc::clone(&slot);
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerMove,
            listener: Rc::new(move |ecx: &mut EventCx<'_, ValidatedEvent<'_>>| {
                let ev = ecx.event();
                let emitted = {
                    let mut s = slot_move.borrow_mut();
                    if s.disabled || s.active_pointer != Some(ev.pointer_id()) {
                        return;
                    }
                    if !ev.is_capture() && (ev.pointer_buttons() & 1) == 0 {
                        s.active_pointer = None;
                        let sample = s.drag.pointer_cancel();
                        (Rc::clone(&s.on_sample), sample)
                    } else {
                        let (lx, ly, w, h) = s.local_coords(ev);
                        let sample = s.drag.pointer_move(lx, ly, w, h, event_ms(ev));
                        (Rc::clone(&s.on_sample), sample)
                    }
                };
                (emitted.0)(emitted.1);
            }),
        }
        .apply(cx, node);

        let slot_up = Rc::clone(&slot);
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerUp,
            listener: Rc::new(move |ecx: &mut EventCx<'_, ValidatedEvent<'_>>| {
                let ev = ecx.event();
                if ev.pointer_button() != 0 {
                    return;
                }
                let emitted = {
                    let mut s = slot_up.borrow_mut();
                    if s.active_pointer != Some(ev.pointer_id()) {
                        return;
                    }
                    s.active_pointer = None;
                    s.last_tick_ms = None;
                    let sample = s.drag.pointer_up(event_ms(ev));
                    (Rc::clone(&s.on_sample), sample)
                };
                let _ = ecx.release_pointer_capture(ecx.current_target());
                (emitted.0)(emitted.1);
            }),
        }
        .apply(cx, node);

        let slot_cancel = Rc::clone(&slot);
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerCancel,
            listener: Rc::new(move |ecx: &mut EventCx<'_, ValidatedEvent<'_>>| {
                let ev = ecx.event();
                let emitted = {
                    let mut s = slot_cancel.borrow_mut();
                    if s.active_pointer != Some(ev.pointer_id()) {
                        return;
                    }
                    s.active_pointer = None;
                    s.last_tick_ms = None;
                    let sample = s.drag.pointer_cancel();
                    (Rc::clone(&s.on_sample), sample)
                };
                let _ = ecx.release_pointer_capture(ecx.current_target());
                (emitted.0)(emitted.1);
            }),
        }
        .apply(cx, node);

        let slot_lost = slot;
        TypedEventModifier::<Interaction> {
            event: InteractionEvent::LostPointerCapture,
            listener: Rc::new(move |ecx: &mut EventCx<'_, ValidatedEvent<'_>>| {
                let ev = ecx.event();
                let emitted = {
                    let mut s = slot_lost.borrow_mut();
                    if s.active_pointer != Some(ev.pointer_id()) {
                        return;
                    }
                    s.active_pointer = None;
                    s.last_tick_ms = None;
                    let sample = s.drag.pointer_cancel();
                    (Rc::clone(&s.on_sample), sample)
                };
                (emitted.0)(emitted.1);
            }),
        }
        .apply(cx, node);
    }
}

/// Extension adding [`Self::on_angular_drag`] to [`Node`] and [`LeafNode`].
pub trait NodeAngularDragExt: Sized {
    /// Attaches a single-pointer [`AngularDrag`] controller with `config` and callback `f`.
    fn on_angular_drag(
        self,
        config: AngularDragConfig,
        f: impl Fn(AngularDragSample) + 'static,
    ) -> Self;
}

#[nativeview_view::origins(callers)]
impl NodeAngularDragExt for Node {
    #[inline]
    fn on_angular_drag(
        self,
        config: AngularDragConfig,
        f: impl Fn(AngularDragSample) + 'static,
    ) -> Self {
        self.with(AngularDragModifier::new(config, f))
    }
}

#[nativeview_view::origins(callers)]
impl NodeAngularDragExt for LeafNode {
    #[inline]
    fn on_angular_drag(
        self,
        config: AngularDragConfig,
        f: impl Fn(AngularDragSample) + 'static,
    ) -> Self {
        self.with(AngularDragModifier::new(config, f))
    }
}
