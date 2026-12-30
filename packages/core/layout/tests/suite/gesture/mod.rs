//! Gesture conformance through `LaidOutScene::resolve_pointer` / `resolve_trackpad` /
//! `tick_gestures`: the core arena ([`arena`]), an installed `GestureEngine` arbitrating with it
//! ([`engine`]), pointer capture around a contact that ends early ([`capture`]), a long press
//! scrubbing the menu it opened ([`held_scrub`]) and trackpad `Magnify` / `Rotate` samples
//! ([`trackpad`]). Every case drives raw samples exactly as hosts send them.

mod arena;
mod capture;
mod engine;
mod held_scrub;
mod trackpad;

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, InteractionEvent, NodeId, NvTrackpadPhase, RawTrackpadInput, ScrollEvent,
    SurfaceId, TimestampUs, NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::Viewport;
use nativeview_layout::{LaidOutScene, PointerResolution, TaffyStoreLayout};
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::tables::{
    core_realization_order, Display, Interaction, Layout, Overlay, OverlayFlags, OverlayLayer, PointerCaptureMode,
    Position, Scroll, ScrollAxes, TouchAction,
};

use InteractionEvent::{
    ContextMenu, GotPointerCapture as Got, LostPointerCapture as Lost, Magnify, PointerCancel as Cancel,
    PointerDown as Down, PointerEnter as Enter, PointerLeave as Leave, PointerMove as Move, PointerUp as Up,
    Press, Rotate,
};

pub(super) const S: SurfaceId = SurfaceId::new(1, 0);

/// ```text
/// root 800×600
/// ├─ list   (0,0) 300×600, vertical scroll, content 1000 tall
/// │  ├─ button  (0,0)   300×100  Press
/// │  ├─ carousel (0,100) 300×100 horizontal scroll, content 900 wide ── slide (0,0) 900×100
/// │  ├─ menu    (0,200) 300×100  ContextMenu (long press)
/// │  ├─ panx    (0,300) 300×100  touch-action: pan-x
/// │  ├─ slider  (0,400) 300×50   capture_on_primary_down
/// │  └─ filler  (0,900) 300×100
/// └─ outside (400,0) 100×100 Press, ContextMenu
/// ```
pub(super) struct Fx {
    pub(super) store: NodeStore,
    pub(super) scene: LaidOutScene<TaffyStoreLayout>,
    pub(super) list: NodeId,
    pub(super) button: NodeId,
    pub(super) carousel: NodeId,
    pub(super) slide: NodeId,
    pub(super) menu: NodeId,
    pub(super) panx: NodeId,
    pub(super) slider: NodeId,
    pub(super) outside: NodeId,
    pub(super) out: EventBatchBuf,
    pub(super) raw: EventBatchBuf,
}

pub(super) fn listeners() -> EventSet<InteractionEvent> {
    [Down, Move, Up, Enter, Leave, Cancel, Got, Lost, Press, ContextMenu, Magnify, Rotate].into_iter().fold(EventSet::default(), EventSet::with)
}

pub(super) fn boxed(tx: &mut nativeview_store::Transaction<'_>, x: f32, y: f32, w: f32, h: f32) -> NodeId {
    let id = tx.create();
    tx.edit::<Layout>(id)
        .position(Position::Absolute)
        .inset_left(Length::points(x))
        .inset_top(Length::points(y))
        .width(Length::points(w))
        .height(Length::points(h));
    id
}

impl Fx {
    pub(super) fn new() -> Self {
        let mut store = NodeStore::new();
        store.set_realization_order(core_realization_order());
        let mut changes = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT).width(Length::points(800.0)).height(Length::points(600.0));
        let list = boxed(&mut tx, 0.0, 0.0, 300.0, 600.0);
        tx.edit::<Scroll>(list).axes(ScrollAxes::Vertical).listeners(EventSet::default().with(ScrollEvent::Scroll));
        let button = boxed(&mut tx, 0.0, 0.0, 300.0, 100.0);
        tx.edit::<Interaction>(button).listeners([Down, Move, Up, Cancel, Got, Lost, Press].into_iter().fold(EventSet::default(), EventSet::with));
        let carousel = boxed(&mut tx, 0.0, 100.0, 300.0, 100.0);
        tx.edit::<Scroll>(carousel).axes(ScrollAxes::Horizontal);
        let slide = boxed(&mut tx, 0.0, 0.0, 900.0, 100.0);
        tx.edit::<Interaction>(slide).listeners(listeners());
        tx.set_children(carousel, &[slide]);
        let menu = boxed(&mut tx, 0.0, 200.0, 300.0, 100.0);
        tx.edit::<Interaction>(menu).listeners(listeners());
        let panx = boxed(&mut tx, 0.0, 300.0, 300.0, 100.0);
        tx.edit::<Interaction>(panx).listeners(listeners()).touch_action(TouchAction::PAN_X);
        let slider = boxed(&mut tx, 0.0, 400.0, 300.0, 50.0);
        tx.edit::<Interaction>(slider).listeners(listeners()).capture_mode(PointerCaptureMode::OnPrimaryDown);
        let filler = boxed(&mut tx, 0.0, 900.0, 300.0, 100.0);
        tx.set_children(list, &[button, carousel, menu, panx, slider, filler]);
        let outside = boxed(&mut tx, 400.0, 0.0, 100.0, 100.0);
        tx.edit::<Interaction>(outside).listeners(listeners());
        tx.set_children(NodeId::ROOT, &[list, outside]);
        tx.commit_into(&mut changes);
        let mut scene = LaidOutScene::new(TaffyStoreLayout::new());
        scene.set_viewport(Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        Self {
            store,
            scene,
            list,
            button,
            carousel,
            slide,
            menu,
            panx,
            slider,
            outside,
            out: EventBatchBuf::with_capacity(16, 64),
            raw: EventBatchBuf::with_capacity(1, 0),
        }
    }

    /// One raw sample of pointer `(ty, id)` at event time `ms`.
    pub(super) fn send(&mut self, kind: InteractionEvent, ty: u8, id: u32, ms: u64, x: f32, y: f32) -> PointerResolution {
        self.send_button(kind, ty, id, 0, ms, x, y)
    }

    /// [`Self::send`] with W3C `button` (and its `buttons` bit while pressed).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn send_button(&mut self, kind: InteractionEvent, ty: u8, id: u32, button: u8, ms: u64, x: f32, y: f32) -> PointerResolution {
        self.raw.clear();
        self.out.clear();
        let buttons = if kind == InteractionEvent::PointerUp || button == 0 { 0 } else { 1u16 << button };
        let flags = EventFlags::EMPTY.with_pointer_button(button);
        self.raw.push_pointer_raw(nativeview_abi::RawPointerInput { surface: S, timestamp: TimestampUs(ms * 1_000), event: kind, x, y, pointer_id: id, buttons, pointer_type: ty, flags });
        let ev = self.raw.as_validated().get(0).expect("one raw sample");
        self.scene.resolve_pointer(&self.store, &ev, &mut self.out).expect("raw pointer sample")
    }

    pub(super) fn touch(&mut self, kind: InteractionEvent, ms: u64, x: f32, y: f32) -> PointerResolution {
        self.send(kind, NV_POINTER_TYPE_TOUCH, 3, ms, x, y)
    }

    /// One raw trackpad sample at event time `ms` (`None`: the scene did not resolve it).
    pub(super) fn trackpad(&mut self, kind: InteractionEvent, ms: u64, x: f32, y: f32, delta: f32, phase: NvTrackpadPhase) -> Option<PointerResolution> {
        self.raw.clear();
        self.out.clear();
        let input = RawTrackpadInput { surface: S, timestamp: TimestampUs(ms * 1_000), x, y, delta, phase, flags: EventFlags::EMPTY };
        self.raw.try_push_trackpad_raw(kind, input).expect("valid trackpad sample");
        let ev = self.raw.as_validated().get(0).expect("one raw sample");
        self.scene.resolve_trackpad(&self.store, &ev, EventSet::EMPTY, &mut self.out)
    }

    pub(super) fn tick(&mut self, now_ms: u64) -> PointerResolution {
        self.out.clear();
        self.scene.tick_gestures(&self.store, S, now_ms, &mut self.out)
    }

    pub(super) fn kinds(&self) -> Vec<(Option<InteractionEvent>, NodeId)> {
        self.out.as_validated().iter().filter(|e| e.interaction().is_some()).map(|e| (e.interaction(), e.node())).collect()
    }

    /// `ScrollEvent::Scroll` reports `(node, y)` of the last batch.
    pub(super) fn scrolls(&self) -> Vec<(NodeId, f32)> {
        self.out.as_validated().iter().filter(|e| e.interaction().is_none()).map(|e| (e.node(), e.y())).collect()
    }

    pub(super) fn offset(&self, id: NodeId) -> (f32, f32) {
        self.scene.scroll_offset(id)
    }

    /// Opens a modal at (600, 400) 100×100 (over empty space): every other node becomes inert.
    pub(super) fn open_modal(&mut self) -> NodeId {
        let mut changes = ChangeSet::default();
        let mut tx = self.store.tx();
        let modal = boxed(&mut tx, 600.0, 400.0, 100.0, 100.0);
        tx.edit::<Layout>(modal).display(Display::Flex);
        tx.edit::<Interaction>(modal).listeners(listeners());
        tx.edit::<Overlay>(modal).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN);
        tx.set_children(NodeId::ROOT, &[self.list, self.outside, modal]);
        tx.commit_into(&mut changes);
        self.scene.commit_frame(&self.store, &changes);
        assert_eq!(self.scene.topmost_modal(), Some(modal));
        modal
    }

    pub(super) fn active(&self, id: NodeId) -> bool {
        self.scene.interaction_state(id).contains(InteractionState::ACTIVE)
    }
}

