//! Pre-dispatch fine-pointer scrollbar hover/jump/drag interceptor, mount hook, and idle fade job
//! for [`super::ScrollArea`].

use std::rc::Rc;

use nativeview_abi::{InteractionEvent, Key64, NV_POINTER_TYPE_TOUCH, NodeId, ValidatedEvent};
use nativeview_engine::LayoutRect;
use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputKinds, InputPriority};
use nativeview_reactive::{
    LocalSignal, ReadSignal, StoredValue, create_effect_with_payload_in_scope, current_scope_id,
    on_node_cleanup_in_scope, untrack,
};
use nativeview_tables::tables::{Interaction, PointerCaptureMode};
use nativeview_view::{
    FrameJob, FrameJobHandle, FrameRank, FrameShare, FrameStep, Modifier, MountCx, NodeRef,
    ViewInputCtx, with_mount_cx,
};

pub use super::ancestors::ThumbDragMeta;
use super::ancestors::{
    ScrollAreaEntry, ScrollAreaRegistry, hit_horizontal_strip, hit_vertical_strip,
    is_descendant_or_self, surface_to_local_box,
};
use super::state::ScrollAreaState;

const SCROLL_AREA_REGISTRY_KEY: u64 = Key64::of("nv.ui.scroll_area.registry").0;
const SCROLL_AREA_INTERCEPTOR_KEY: u64 = Key64::of("nv.ui.scroll_area.fine_interceptor").0;

struct ScrollAreaFineInterceptor {
    registry: Rc<ScrollAreaRegistry>,
}

impl InputInterceptor<ViewInputCtx<'_>> for ScrollAreaFineInterceptor {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut ViewInputCtx<'_>) -> Disposition {
        let Some(kind) = ev.interaction() else {
            return Disposition::PassThrough;
        };
        let entries = self.registry.entries.borrow();
        if entries.is_empty() {
            return Disposition::PassThrough;
        }
        let anc = self.registry.anc_metrics.borrow();

        // 0. Keyboard input clears any stale press suppression so keyboard activation is never swallowed.
        if kind == InteractionEvent::KeyDown {
            for e in entries.iter() {
                e.clear_press_suppression();
            }
            return Disposition::PassThrough;
        }

        // 1. Handle `Press` BEFORE any `ev.pointer_id()` lookup (`Press` stores `click_count` in
        //    payload word 2, NOT `pointer_id`!). Consume strictly when correlated to the suppressed
        //    gesture's target; clear unconditionally so no unrelated activation is ever swallowed.
        if kind == InteractionEvent::Press {
            if let Some(e) = entries
                .iter()
                .rev()
                .find(|e| is_descendant_or_self(cx.store(), ev.node(), e.root))
            {
                let mut cur = e.drag.get();
                if cur.suppress_next_press {
                    let expected = cur.suppressed_press_target.take();
                    cur.suppress_next_press = false;
                    cur.awaiting_post_up_capture_loss = false;
                    e.drag.set(cur);
                    let matches = expected.is_none_or(|down| {
                        down == ev.node() || is_descendant_or_self(cx.store(), down, ev.node())
                    });
                    if matches {
                        return Disposition::ConsumedPreventDefault;
                    }
                }
            }
            for e in entries.iter() {
                e.clear_press_suppression();
            }
            return Disposition::PassThrough;
        }

        // 2. Touch contacts clear stale suppression on idle entries (never wiping an active or
        //    just-released mouse thumb drag!) and pass straight through to `viewport`'s native
        //    `CoreRecognizer::ScrollDrag`.
        if ev.pointer_type() == NV_POINTER_TYPE_TOUCH {
            for e in entries.iter() {
                let d = e.drag.get();
                if !d.active
                    && !d.awaiting_post_up_capture_loss
                    && matches!(
                        kind,
                        InteractionEvent::PointerDown
                            | InteractionEvent::PointerCancel
                            | InteractionEvent::LostPointerCapture
                    )
                {
                    e.clear_press_suppression();
                }
                if !d.active && is_descendant_or_self(cx.store(), ev.node(), e.root) {
                    e.state.with_mut(|s| {
                        s.coarse_touch = true;
                        s.v_hovered = false;
                        s.h_hovered = false;
                    });
                }
            }
            return Disposition::PassThrough;
        }

        // 3. Active mouse thumb drag holds exclusive ownership for its `pointer_id` (pointer events only).
        if let Some(e) = entries
            .iter()
            .find(|e| e.drag.get().active && e.drag.get().pointer_id == ev.pointer_id())
        {
            match kind {
                InteractionEvent::PointerMove => {
                    if (ev.pointer_buttons() & 1) == 0 {
                        let _ = cx.release_pointer_capture(ev, e.root);
                        e.end_drag(true);
                        cx.mark_changed();
                        return Disposition::PassThrough;
                    }
                    let cur = e.drag.get();
                    if let (Some(vp_node), Some(vp_rect)) =
                        (e.vp_ref.get(), untrack(|| e.vp_rect.get()))
                        && let Some((lx, ly)) = surface_to_local_box(
                            cx.store(),
                            vp_node,
                            vp_rect,
                            ev.x(),
                            ev.y(),
                            &entries,
                            &anc,
                        )
                    {
                        let delta = (if cur.vertical { ly } else { lx }) - cur.start_axis_px;
                        let target = e.state.with_untracked(|s| {
                            s.drag_offset(cur.vertical, cur.start_scroll, delta)
                        });
                        (e.seek)(cur.vertical, target);
                        cx.mark_changed();
                    }
                    return Disposition::ConsumedPreventDefault;
                }
                InteractionEvent::PointerUp => {
                    if ev.pointer_button() != 0 && (ev.pointer_buttons() & 1) != 0 {
                        return Disposition::ConsumedPreventDefault;
                    }
                    let _ = cx.release_pointer_capture(ev, e.root);
                    e.end_drag(false);
                    cx.mark_changed();
                    return Disposition::ConsumedPreventDefault;
                }
                InteractionEvent::PointerCancel | InteractionEvent::LostPointerCapture => {
                    let _ = cx.release_pointer_capture(ev, e.root);
                    e.end_drag(true);
                    cx.mark_changed();
                    return Disposition::ConsumedPreventDefault;
                }
                _ => return Disposition::PassThrough,
            }
        }

        // 3b. Normal post-`PointerUp` `LostPointerCapture` precedes `Press`: keep `suppress_next_press`.
        if kind == InteractionEvent::LostPointerCapture
            && let Some(e) = entries.iter().find(|e| {
                let d = e.drag.get();
                d.awaiting_post_up_capture_loss && d.pointer_id == ev.pointer_id()
            })
        {
            let mut cur = e.drag.get();
            cur.awaiting_post_up_capture_loss = false;
            e.drag.set(cur);
            return Disposition::PassThrough;
        }

        // 4. Find deepest mounted ScrollArea ancestor of `ev.node()`.
        let Some(e) = entries
            .iter()
            .rev()
            .find(|e| is_descendant_or_self(cx.store(), ev.node(), e.root))
        else {
            if matches!(
                kind,
                InteractionEvent::PointerDown
                    | InteractionEvent::PointerCancel
                    | InteractionEvent::LostPointerCapture
            ) {
                for entry in entries.iter() {
                    entry.clear_press_suppression();
                }
            }
            return Disposition::PassThrough;
        };

        if matches!(
            kind,
            InteractionEvent::PointerCancel | InteractionEvent::LostPointerCapture
        ) {
            e.clear_press_suppression();
            return Disposition::PassThrough;
        }
        if kind == InteractionEvent::PointerLeave {
            if ev.node() == e.root {
                e.state.with_mut(|s| {
                    s.container_hovered = false;
                    s.v_hovered = false;
                    s.h_hovered = false;
                });
                cx.mark_changed();
            }
            return Disposition::PassThrough;
        }
        if !untrack(|| e.can_hover.get()) {
            return Disposition::PassThrough;
        }
        let (Some(vp_node), Some(vp_rect)) = (e.vp_ref.get(), untrack(|| e.vp_rect.get())) else {
            return Disposition::PassThrough;
        };
        let Some((lx, ly)) =
            surface_to_local_box(cx.store(), vp_node, vp_rect, ev.x(), ev.y(), &entries, &anc)
        else {
            return Disposition::PassThrough;
        };

        match kind {
            InteractionEvent::PointerDown => {
                // Any fresh PointerDown clears stale press suppression from a prior incomplete gesture.
                e.clear_press_suppression();
                if e.drag.get().active || ev.pointer_button() != 0 {
                    return Disposition::PassThrough;
                }
                let (vm, hm, on_left, sx, sy) = e.state.with_untracked(|s| {
                    (
                        s.vertical_thumb(),
                        s.horizontal_thumb(),
                        s.vertical_on_left(),
                        s.scroll_x,
                        s.scroll_y,
                    )
                });
                let hit_v = vm.visible
                    && vm.opacity > 0.0
                    && hit_vertical_strip(lx, ly, vp_rect.width, vp_rect.height, on_left);
                let hit_h = !hit_v
                    && hm.visible
                    && hm.opacity > 0.0
                    && hit_horizontal_strip(lx, ly, vp_rect.width, vp_rect.height);
                if hit_v {
                    if ly >= vm.offset_px && ly <= vm.offset_px + vm.length_px {
                        let _ = cx.set_pointer_capture(ev, e.root);
                        e.drag.set(ThumbDragMeta {
                            active: true,
                            vertical: true,
                            pointer_id: ev.pointer_id(),
                            start_axis_px: ly,
                            start_scroll: sy,
                            suppress_next_press: true,
                            suppressed_press_target: Some(ev.node()),
                            awaiting_post_up_capture_loss: false,
                        });
                        e.state.with_mut(|s| {
                            s.coarse_touch = false;
                            s.v_dragging = true;
                            s.v_hovered = true;
                        });
                    } else {
                        e.drag.set(ThumbDragMeta {
                            suppress_next_press: true,
                            suppressed_press_target: Some(ev.node()),
                            awaiting_post_up_capture_loss: false,
                            ..e.drag.get()
                        });
                        let target = e.state.with_untracked(|s| s.track_jump_offset(true, ly));
                        (e.seek)(true, target);
                    }
                    cx.mark_changed();
                    Disposition::ConsumedPreventDefault
                } else if hit_h {
                    if lx >= hm.offset_px && lx <= hm.offset_px + hm.length_px {
                        let _ = cx.set_pointer_capture(ev, e.root);
                        e.drag.set(ThumbDragMeta {
                            active: true,
                            vertical: false,
                            pointer_id: ev.pointer_id(),
                            start_axis_px: lx,
                            start_scroll: sx,
                            suppress_next_press: true,
                            suppressed_press_target: Some(ev.node()),
                            awaiting_post_up_capture_loss: false,
                        });
                        e.state.with_mut(|s| {
                            s.coarse_touch = false;
                            s.h_dragging = true;
                            s.h_hovered = true;
                        });
                    } else {
                        e.drag.set(ThumbDragMeta {
                            suppress_next_press: true,
                            suppressed_press_target: Some(ev.node()),
                            awaiting_post_up_capture_loss: false,
                            ..e.drag.get()
                        });
                        let target = e.state.with_untracked(|s| s.track_jump_offset(false, lx));
                        (e.seek)(false, target);
                    }
                    cx.mark_changed();
                    Disposition::ConsumedPreventDefault
                } else {
                    Disposition::PassThrough
                }
            }
            InteractionEvent::PointerMove => {
                let mut changed = false;
                e.state.with_mut(|s| {
                    let on_left = s.vertical_on_left();
                    let vh = s.vertical_thumb().visible
                        && hit_vertical_strip(lx, ly, vp_rect.width, vp_rect.height, on_left);
                    let hh = !vh
                        && s.horizontal_thumb().visible
                        && hit_horizontal_strip(lx, ly, vp_rect.width, vp_rect.height);
                    if s.v_hovered != vh
                        || s.h_hovered != hh
                        || s.coarse_touch
                        || !s.container_hovered
                    {
                        s.coarse_touch = false;
                        s.container_hovered = true;
                        s.v_hovered = vh;
                        s.h_hovered = hh;
                        changed = true;
                    }
                });
                if changed {
                    cx.mark_changed();
                }
                Disposition::PassThrough
            }
            _ => Disposition::PassThrough,
        }
    }
}

#[doc(hidden)]
pub struct ScrollAreaHookMod {
    pub vp_ref: NodeRef,
    pub vp_rect: ReadSignal<Option<LayoutRect>>,
    pub state: LocalSignal<ScrollAreaState>,
    pub drag: StoredValue<ThumbDragMeta>,
    pub can_hover: LocalSignal<bool>,
    pub seek: Rc<dyn Fn(bool, f32)>,
    pub idle_job: Option<FrameJobHandle>,
}

impl Modifier for ScrollAreaHookMod {
    fn apply(self, cx: &mut MountCx<'_>, root: NodeId) {
        cx.tx
            .edit::<Interaction>(root)
            .capture_mode(PointerCaptureMode::None)
            .listen(InteractionEvent::PointerDown)
            .listen(InteractionEvent::PointerMove)
            .listen(InteractionEvent::PointerUp)
            .listen(InteractionEvent::PointerCancel)
            .listen(InteractionEvent::LostPointerCapture)
            .listen(InteractionEvent::PointerLeave)
            .listen(InteractionEvent::Press);
        let Some(reg) = cx.surface_state(SCROLL_AREA_REGISTRY_KEY, ScrollAreaRegistry::default)
        else {
            return;
        };
        let kinds = InputKinds::EMPTY
            .with(InteractionEvent::PointerDown)
            .with(InteractionEvent::PointerMove)
            .with(InteractionEvent::PointerUp)
            .with(InteractionEvent::PointerCancel)
            .with(InteractionEvent::LostPointerCapture)
            .with(InteractionEvent::PointerLeave)
            .with(InteractionEvent::Press)
            .with(InteractionEvent::KeyDown);
        let reg_ic = Rc::clone(&reg);
        cx.ensure_input_interceptor(
            SCROLL_AREA_INTERCEPTOR_KEY,
            kinds,
            InputPriority::HIGH,
            move || Box::new(ScrollAreaFineInterceptor { registry: reg_ic }),
        );
        reg.entries.borrow_mut().push(ScrollAreaEntry {
            root,
            vp_ref: self.vp_ref,
            vp_rect: self.vp_rect,
            state: self.state,
            drag: self.drag,
            can_hover: self.can_hover,
            seek: self.seek,
            idle_job: self.idle_job,
        });
        ScrollAreaRegistry::subscribe_ancestors(&reg, cx, root);
        let scope = cx.node_scope(root).unwrap_or_else(current_scope_id);
        let attached = LocalSignal::new(false);
        cx.on_node_post_mount(root, move |_| {
            attached.set_if_changed(true);
        });
        let reg_post = Rc::clone(&reg);
        create_effect_with_payload_in_scope(scope, move |payload| {
            if !attached.get() {
                return;
            }
            let _ = with_mount_cx(payload, |cx| {
                if cx.store().is_live(root) {
                    ScrollAreaRegistry::subscribe_ancestors(&reg_post, cx, root);
                }
            });
        });
        let reg_drop = Rc::clone(&reg);
        on_node_cleanup_in_scope(scope, scope, move |_, _| {
            reg_drop.entries.borrow_mut().retain(|e| e.root != root);
        });
    }
}

#[doc(hidden)]
pub struct IdleFadeJob {
    pub state: LocalSignal<ScrollAreaState>,
}

impl FrameJob for IdleFadeJob {
    fn rank(&self) -> FrameRank {
        FrameRank::Background
    }
    fn share(&self) -> FrameShare {
        FrameShare {
            budget_us: nativeview_abi::DurationUs(500),
            max_steps: 1,
        }
    }
    fn step(&self, _cx: &mut MountCx<'_>) -> FrameStep {
        let _ = self.state.try_write(|s| s.on_idle_timeout());
        FrameStep::Done
    }
}
