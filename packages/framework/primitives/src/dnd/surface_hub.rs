//! Surface-shared multi-provider `ViewFrameTick` + `InputInterceptor` hub and pending scroll
//! flush modifier for [`super::coordinator::DragDropCoordinator`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, Key64, SurfaceId, ValidatedEvent};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputKinds, InputPriority};
use nativeview_reactive::{
    create_effect, create_effect_with_payload_in_scope, current_scope_id, on_cleanup, untrack,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_view::{Modifier, MountCx, ViewFrameTick, ViewInputCtx, use_scroll_around, with_mount_cx};

use super::coordinator::DragDropCoordinator;
use super::geometry::DndPoint;

const DND_SURFACE_KEY: u64 = Key64::of("nv.primitives.dnd.surface_hub").0;

const DND_INTERCEPT_KINDS: InputKinds = InputKinds::from_raw(
    (1 << InteractionEvent::PointerMove as u32)
        | (1 << InteractionEvent::PointerUp as u32)
        | (1 << InteractionEvent::PointerCancel as u32)
        | (1 << InteractionEvent::LostPointerCapture as u32)
        | (1 << InteractionEvent::Press as u32)
        | (1 << InteractionEvent::KeyDown as u32),
);

#[derive(Default)]
struct DndSurfaceHub {
    next_token: Cell<u64>,
    coordinators: RefCell<Vec<(u64, DragDropCoordinator)>>,
}

impl DndSurfaceHub {
    fn register(&self, coord: DragDropCoordinator) -> u64 {
        let token = self.next_token.get().wrapping_add(1).max(1);
        self.next_token.set(token);
        self.coordinators.borrow_mut().push((token, coord));
        token
    }

    fn unregister(&self, token: u64) {
        self.coordinators.borrow_mut().retain(|(t, _)| *t != token);
    }

    fn snapshot_len(&self) -> usize {
        self.coordinators.borrow().len()
    }

    fn get_at(&self, idx: usize) -> Option<DragDropCoordinator> {
        self.coordinators.borrow().get(idx).map(|(_, c)| *c)
    }
}

struct DndSurfaceDriver(Rc<DndSurfaceHub>);

impl ViewFrameTick for DndSurfaceDriver {
    fn tick(&mut self, _store: &NodeStore, _surface: SurfaceId, now_ms: u64) -> bool {
        let mut any = false;
        let len = self.0.snapshot_len();
        for i in 0..len {
            if let Some(coord) = self.0.get_at(i) {
                any |= coord.tick(now_ms);
            }
        }
        any
    }

    fn demand(&self, now_ms: u64) -> TickDemand {
        let mut combined = TickDemand::Idle;
        let list = self.0.coordinators.borrow();
        for (_, coord) in list.iter() {
            combined = combined.merge(coord.tick_demand(now_ms));
            if matches!(combined, TickDemand::NextFrame) {
                break;
            }
        }
        combined
    }
}

impl<'a> InputInterceptor<ViewInputCtx<'a>> for DndSurfaceDriver {
    fn intercept(&mut self, ev: &ValidatedEvent<'_>, cx: &mut ViewInputCtx<'a>) -> Disposition {
        let now_ms = ev.timestamp().0 / 1_000;
        let len = self.0.snapshot_len();
        match ev.interaction() {
            Some(InteractionEvent::Press) => {
                for i in 0..len {
                    if let Some(coord) = self.0.get_at(i)
                        && coord.consume_suppressed_click(cx.store(), ev.node(), now_ms)
                    {
                        return Disposition::Consumed;
                    }
                }
                Disposition::PassThrough
            }
            Some(InteractionEvent::PointerMove) => {
                let pt = DndPoint::new(ev.x(), ev.y());
                let pid = ev.pointer_id();
                for i in 0..len {
                    if let Some(coord) = self.0.get_at(i)
                        && coord.has_active_or_pending_pointer()
                    {
                        coord.pointer_move(pid, pt, now_ms);
                        cx.mark_changed();
                    }
                }
                Disposition::PassThrough
            }
            Some(InteractionEvent::PointerUp) if ev.pointer_button() == 0 => {
                let pt = DndPoint::new(ev.x(), ev.y());
                let pid = ev.pointer_id();
                for i in 0..len {
                    if let Some(coord) = self.0.get_at(i)
                        && coord.has_active_or_pending_pointer()
                    {
                        coord.pointer_up(pid, pt, now_ms);
                        cx.mark_changed();
                    }
                }
                Disposition::PassThrough
            }
            Some(InteractionEvent::PointerCancel | InteractionEvent::LostPointerCapture) => {
                let pid = ev.pointer_id();
                for i in 0..len {
                    if let Some(coord) = self.0.get_at(i)
                        && coord.has_active_or_pending_pointer()
                    {
                        coord.pointer_cancel(pid, now_ms);
                        cx.mark_changed();
                    }
                }
                Disposition::PassThrough
            }
            Some(InteractionEvent::KeyDown) if !ev.is_composing() && ev.key() == "Escape" => {
                let mut cancelled = false;
                for i in 0..len {
                    if let Some(coord) = self.0.get_at(i)
                        && coord.is_dragging_untracked()
                    {
                        coord.cancel(now_ms);
                        cx.mark_changed();
                        cancelled = true;
                    }
                }
                if cancelled {
                    Disposition::Consumed
                } else {
                    Disposition::PassThrough
                }
            }
            _ => Disposition::PassThrough,
        }
    }
}

pub(crate) struct CoordinatorDriverModifier {
    pub coordinator: DragDropCoordinator,
}

impl Modifier for CoordinatorDriverModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let coord = self.coordinator;
        let scope = current_scope_id();

        if let Some(hub) = cx.surface_state(DND_SURFACE_KEY, DndSurfaceHub::default) {
            let token = hub.register(coord);
            let tick_hub = Rc::clone(&hub);
            cx.ensure_frame_tick(DND_SURFACE_KEY, move || {
                Box::new(DndSurfaceDriver(tick_hub))
            });
            let input_hub = Rc::clone(&hub);
            cx.ensure_input_interceptor(
                DND_SURFACE_KEY,
                DND_INTERCEPT_KINDS,
                InputPriority::HIGH,
                move || Box::new(DndSurfaceDriver(input_hub)),
            );
            on_cleanup(move || {
                hub.unregister(token);
                coord.set_provider_on_event(None);
                coord.cancel(0);
            });
        } else {
            on_cleanup(move || {
                coord.set_provider_on_event(None);
                coord.cancel(0);
            });
        }

        // Where people see an item depends on all that is scrolled around this. It only matters while they hold one.
        let outer = use_scroll_around(move || coord.is_held().then_some(node));
        create_effect(move || {
            let outer = outer.get();
            untrack(|| coord.set_outer_scroll(outer));
        });

        let mut initialized = false;
        create_effect_with_payload_in_scope(scope, move |payload| {
            coord.track_scroll_flush();
            if !core::mem::replace(&mut initialized, true) {
                return;
            }
            untrack(|| {
                let _ = with_mount_cx(payload, |mcx| {
                    coord.drain_scroll_requests(&mut mcx.tx);
                });
            });
        });
    }
}
