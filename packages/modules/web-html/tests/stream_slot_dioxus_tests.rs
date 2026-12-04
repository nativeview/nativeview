//! Integration tests for `NvStreamSlot` / `StreamBoundary` Dioxus table attachment.

use nativeview_abi::{EventBatchBuf, FrameId, NodeId, SurfaceId, TimestampUs};
use nativeview_dioxus::prelude::*;
use nativeview_dioxus::DioxusSurface;
use nativeview_tables::TestIdExt;
use nativeview_web_html::{NvStreamSlot, StreamBoundary, StreamSlotRole};

#[component]
fn SlotRoleApp() -> Element {
    let mut phase = use_signal(|| 0u8);
    let p = phase();
    rsx! {
        view {
            pressable { test_id: "next", onpress: move |_| phase += 1, text { "next" } }
            if p == 0 {
                NvStreamSlot { slot_id: "draft", role: StreamSlotRole::Input, test_id: "slot",
                    text { "form" }
                }
            } else if p == 1 {
                NvStreamSlot { slot_id: "draft", test_id: "slot", text { "out" } }
            }
        }
    }
}

#[test]
fn stream_slot_role_is_a_typed_boundary_column_that_updates_and_clears() {
    let mut surface = DioxusSurface::new(SurfaceId::ROOT, SlotRoleApp);
    surface.reconcile(FrameId(1));
    let role = |s: &DioxusSurface| {
        let slot = s.store().get_by_test_id("slot").unwrap_or_else(|e| panic!("{e}"));
        let b = s.store().try_row::<StreamBoundary>(slot).expect("boundary row");
        (b.stream_slot().to_owned(), b.slot_role())
    };
    assert_eq!(role(&surface), ("draft".to_owned(), Some(StreamSlotRole::Input)));

    let press = |s: &mut DioxusSurface, frame| {
        let btn = s.store().get_by_test_id("next").unwrap_or_else(|e| panic!("{e}"));
        let mut evs = EventBatchBuf::new();
        evs.push_press(SurfaceId::ROOT, btn, TimestampUs::ZERO, 1.0, 1.0);
        assert!(s.dispatch_events(evs.as_validated()));
        s.reconcile(FrameId(frame));
    };
    press(&mut surface, 2);
    assert_eq!(role(&surface), ("draft".to_owned(), Some(StreamSlotRole::Output)));

    press(&mut surface, 3);
    let mut stack = vec![NodeId::ROOT];
    while let Some(id) = stack.pop() {
        assert!(!surface.store().has::<StreamBoundary>(id), "slot removed: no boundary left");
        stack.extend_from_slice(surface.store().children(id));
    }
    assert_eq!(StreamSlotRole::from_attr("bogus"), None);
}
