//! Surface-shared multi-provider `ViewFrameTick` + `InputInterceptor` hub and pending scroll
//! flush modifier for [`super::coordinator::DragDropCoordinator`].

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, Key64, SurfaceId, ValidatedEvent};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::input::{Disposition, InputInterceptor, InputKinds, InputPriority};
use nativeview_engine::tracker::{PointerKey, PointerType};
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
            Some(kind @ (InteractionEvent::PointerMove | InteractionEvent::PointerUp
                | InteractionEvent::PointerCancel | InteractionEvent::LostPointerCapture)) =>
            {
                if kind == InteractionEvent::PointerUp && ev.pointer_button() != 0 {
                    return Disposition::PassThrough;
                }
                let Some(pointer) = PointerType::try_from_u8(ev.pointer_type()) else {
                    return Disposition::PassThrough;
                };
                let pointer = PointerKey::new(pointer, ev.pointer_id());
                let pt = DndPoint::new(ev.x(), ev.y());
                for i in 0..len {
                    let Some(coord) = self.0.get_at(i) else { continue };
                    if kind == InteractionEvent::PointerUp {
                        coord.let_go(pointer, now_ms);
                    }
                    if coord.pointer_key() != Some(pointer) {
                        continue;
                    }
                    let owner = || coord.pointer_owner().filter(|&node| cx.store().is_connected(node));
                    match kind {
                        InteractionEvent::PointerMove => {
                            let was_dragging = coord.is_dragging_untracked();
                            coord.pointer_move(pointer.id, pt, now_ms);
                            // A pen already routes to the item on down. Reaffirm that
                            // capture once when its drag wins, even inside menu slop.
                            if !was_dragging && coord.is_dragging_untracked()
                                && let Some(owner) = owner()
                                && (cx.pointer_owner(ev) == Some(owner) || (ev.is_capture() && ev.bubbles()))
                            {
                                cx.set_pointer_capture(ev, owner);
                            }
                        }
                        InteractionEvent::PointerUp => coord.pointer_up(pointer.id, pt, now_ms),
                        // Only a transfer to the live item leaves its drag intact.
                        InteractionEvent::LostPointerCapture
                            if owner().is_some_and(|node| node != ev.node() && cx.pointer_owner(ev) == Some(node)) =>
                        {
                            continue;
                        }
                        _ => coord.pointer_cancel(pointer.id, now_ms),
                    }
                    cx.mark_changed();
                }
                Disposition::PassThrough
            }
            Some(InteractionEvent::KeyDown) if ev.is_close_request_key_down() => {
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

        // A stationary long press activates on the frame clock, before the next move.
        create_effect_with_payload_in_scope(scope, move |payload| {
            if coord.is_dragging() && let Some((key, owner)) = coord.pointer_key().zip(coord.pointer_owner()) {
                let _ = with_mount_cx(payload, |cx| cx.claim_implicit_pointer(key, owner));
            }
        });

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

#[cfg(test)]
mod tests {
    use crate::dnd::{Container, Root, Sortable};
    use nativeview_abi::{
        EventBatchBuf, EventFlags, FrameId, InteractionEvent::*, NV_POINTER_TYPE_PEN,
        NV_POINTER_TYPE_TOUCH, PointerEventInput, SurfaceId, TimestampUs,
    };
    use nativeview_tables::TestIdExt;
    use nativeview_view::{AnyView, Node, ReactiveSurface};

    #[test]
    fn touch_drag_claims_only_its_own_item_after_activation() {
        for from_tick in [false, true] {
            let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
                let item = Sortable::builder()
                    .item_id("card").index(0).label("Card")
                    .children(AnyView::new(Node::new().test_id("hit").on_press(|_| {})))
                    .build();
                let lane = Container::builder()
                    .container_id("lane").label("Lane")
                    .children(AnyView::new(item)).build();
                Root::builder().children(AnyView::new(lane)).build()
            });
            surface.reconcile(FrameId(1));
            let hit = surface.store().get_by_test_id("hit").expect("child of the sortable");
            let item = surface.store().parent(hit).expect("the sortable");
            let mut send = |event, pointer_type, pointer_id, ms: u64, x, flags| {
                let mut batch = EventBatchBuf::new();
                batch.push_pointer(PointerEventInput {
                    pointer_id, pointer_type, flags, buttons: 1, primary: true,
                    ..PointerEventInput::at(SurfaceId::ROOT, hit, TimestampUs(ms * 1000), event, x, 40.)
                });
                surface.dispatch_events(batch.as_validated());
                if from_tick && ms == 116 {
                    surface.tick(580);
                    surface.reconcile(FrameId(2));
                }
                let mut requests = Vec::new();
                surface.drain_pointer_capture_requests(&mut |r| requests.push(r));
                requests
            };
            let touch = NV_POINTER_TYPE_TOUCH;
            let implicit = EventFlags::CAPTURE;
            assert!(send(PointerDown, touch, 10, 100, 50., implicit).is_empty());
            let early = send(PointerMove, touch, 10, 116, 51., implicit);
            assert_eq!(early.len(), usize::from(from_tick));
            assert!(send(PointerMove, touch, 11, 580, 80., implicit).is_empty());
            assert!(send(PointerMove, NV_POINTER_TYPE_PEN, 10, 580, 80., implicit).is_empty());
            let claims = if from_tick { early } else { send(PointerMove, touch, 10, 580, 50., implicit) };
            assert_eq!(claims.len(), 1, "from tick {from_tick}");
            let claim = claims[0];
            assert!(claim.capture);
            assert_eq!((claim.key.id, claim.node), (10, item));
            let exclusive = implicit.union(EventFlags::NO_BUBBLE);
            assert!(send(PointerMove, touch, 10, 596, 90., exclusive).is_empty());
            assert!(send(PointerCancel, touch, 10, 612, 90., exclusive).is_empty());
            assert!(send(PointerMove, touch, 10, 628, 95., implicit).is_empty());
        }
    }
}
