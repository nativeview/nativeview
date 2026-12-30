//! Contacts whose end the host never reports. A pointer id alone does not name a contact: devices
//! number theirs independently, and only a primary press proves that an earlier one is over.
use super::*;
use InteractionEvent::*;
use nativeview_abi::{EventFlags, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_TOUCH};

const DRAWER: &str = "nv-drawer";
const MOUSE: u8 = NV_POINTER_TYPE_MOUSE;
const PEN: u8 = NV_POINTER_TYPE_PEN;
const TOUCH: u8 = NV_POINTER_TYPE_TOUCH;

struct Drawer {
    surface: ReactiveSurface,
    controller: DrawerController,
    us: u64,
}

impl Drawer {
    fn new() -> Self {
        let slot = Rc::new(Cell::new(None));
        let out = slot.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            DrawerNavigator::new(
                Text("Panel"),
                LazyChildren::new(move || {
                    out.set(try_use_drawer());
                    Text("Content")
                }),
            )
            .drawer_width_px(250.)
            .reduced_motion(true)
        });
        surface.reconcile(FrameId(1));
        layout(&mut surface, DRAWER, 400.);
        surface.reconcile(FrameId(2));
        Self { surface, controller: slot.get().expect("drawer mounted"), us: 1_000 }
    }

    fn send(&mut self, (device, id): (u8, u32), primary: bool, kind: InteractionEvent, x: f32) {
        self.us += 200_000;
        let node = mounted_node(&self.surface, DRAWER);
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput {
            pointer_id: id,
            pointer_type: device,
            primary,
            flags: EventFlags::EMPTY,
            buttons: u16::from(kind != PointerUp),
            ..PointerEventInput::at(SID, node, TimestampUs(self.us), kind, x, 20.)
        });
        self.surface.dispatch_events(batch.as_validated());
        self.surface.drain_pointer_capture_requests(&mut |_| {});
    }

    fn progress(&mut self) -> f32 {
        let controller = self.controller;
        self.surface.run_in_runtime(|| controller.progress())
    }

    fn opens_with(&mut self, contact: (u8, u32), primary: bool) -> bool {
        self.send(contact, primary, PointerDown, 5.);
        self.send(contact, primary, PointerMove, 130.);
        self.send(contact, primary, PointerUp, 200.);
        let controller = self.controller;
        self.surface.run_in_runtime(|| controller.is_open())
    }
}

#[test]
fn a_primary_press_replaces_a_contact_whose_end_was_lost() {
    for device in [TOUCH, PEN] {
        for dragged in [false, true] {
            let mut d = Drawer::new();
            d.send((device, 10), true, PointerDown, 5.);
            if dragged {
                d.send((device, 10), true, PointerMove, 130.);
                assert_eq!(d.progress(), 0.5);
            }
            assert!(!d.opens_with((device, 11), false), "a second finger waits its turn");
            assert_eq!(d.progress(), if dragged { 0.5 } else { 0. });
            assert!(d.opens_with((device, 12), true), "device {device}, dragged {dragged}");
            assert_eq!(d.progress(), 1.);
        }
    }
}

#[test]
fn another_device_takes_a_pending_press_but_never_a_drag() {
    for (first, second) in [(TOUCH, MOUSE), (MOUSE, TOUCH), (TOUCH, PEN), (PEN, TOUCH)] {
        let mut d = Drawer::new();
        d.send((first, 1), true, PointerDown, 5.);
        assert!(d.opens_with((second, 1), true), "{first} rests, {second} swipes");

        let mut d = Drawer::new();
        d.send((first, 1), true, PointerDown, 5.);
        d.send((first, 1), true, PointerMove, 130.);
        assert!(!d.opens_with((second, 1), true), "{first} drags, {second} must wait");
        assert_eq!(d.progress(), 0.5);
        d.send((first, 1), true, PointerUp, 200.);
        assert_eq!(d.progress(), 1., "{first} still owns its drag");
    }
}

#[test]
fn a_hovering_mouse_with_the_same_id_does_not_end_a_touch() {
    let mut d = Drawer::new();
    d.send((TOUCH, 1), true, PointerDown, 5.);
    for kind in [PointerMove, PointerLeave, PointerCancel] {
        d.send((MOUSE, 1), true, kind, 300.);
    }
    d.send((TOUCH, 1), true, PointerMove, 130.);
    assert_eq!(d.progress(), 0.5);
}

#[test]
fn leaving_the_navigator_ends_a_pending_press_but_not_a_drag() {
    let mut d = Drawer::new();
    d.send((MOUSE, 1), true, PointerDown, 5.);
    d.send((MOUSE, 1), true, PointerLeave, 5.);
    d.send((MOUSE, 1), true, PointerMove, 130.);
    assert_eq!(d.progress(), 0., "the press left before it became a swipe");
    d.send((MOUSE, 1), true, PointerDown, 5.);
    d.send((MOUSE, 1), true, PointerMove, 130.);
    d.send((MOUSE, 1), true, PointerLeave, 130.);
    d.send((MOUSE, 1), true, PointerMove, 180.);
    assert_eq!(d.progress(), 0.7, "a captured drag goes on outside");
}
