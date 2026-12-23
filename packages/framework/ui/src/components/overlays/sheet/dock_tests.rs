use std::cell::{Cell, RefCell};
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, InteractionEvent, PointerEventInput, SurfaceId,
    TimestampUs, NV_POINTER_TYPE_TOUCH,
};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_interop::traits::{KeyboardInsetFlags, KeyboardInsets};
use nativeview_reactive::{LocalSignal, Signal, StoredValue};
use nativeview_tables::tables::{CursorKind, DebugId, Interaction};
use nativeview_tables::TestIdExt;
use nativeview_view::{view, ReactiveSurface, TraitValueScope};

use super::{use_sheet_dock, Sheet, SheetDetent, SheetDock, SheetEdge};
use crate::components::layout::keyboard::avoiding::use_keyboard_insets;
use crate::theme::{Theme, ThemeProvider};

#[test]
fn docked_sheet_close_event_docks_and_returns_focus_to_dock_id() {
    let docked_count = Rc::new(Cell::new(0u32));
    let closed_count = Rc::new(Cell::new(0u32));
    let last_focus = Rc::new(RefCell::new(Option::<String>::None));
    let d_cnt = Rc::clone(&docked_count);
    let c_cnt = Rc::clone(&closed_count);
    let l_foc = Rc::clone(&last_focus);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = Signal::new(true);
        let dock = use_sheet_dock("close-docks-draft");
        let d_cnt = Rc::clone(&d_cnt);
        let c_cnt = Rc::clone(&c_cnt);
        let l_foc = Rc::clone(&l_foc);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                SheetDock(
                    id: "ks-test-dock-pill",
                    dock: dock,
                    floating: true,
                    test_id: "close-docks-pill",
                    on_press: move |()| open.set(true),
                ) {
                    Text("Draft")
                }
                Sheet(
                    open: open,
                    edge: SheetEdge::Bottom,
                    dock: dock,
                    detents: vec![SheetDetent::Full],
                    viewport_extent: 800.0,
                    test_id: "close-docks-sheet",
                    previous_focus: move || {
                        if dock.is_docked() {
                            Some("ks-test-dock-pill")
                        } else {
                            Some("ks-test-open-btn")
                        }
                    },
                    on_open_change: move |next: bool| open.set(next),
                    on_dock: move |()| {
                        d_cnt.set(d_cnt.get() + 1);
                        open.set(false);
                    },
                    on_close: move |()| {
                        c_cnt.set(c_cnt.get() + 1);
                        open.set(false);
                    },
                    on_focus_change: move |fid: Option<String>| *l_foc.borrow_mut() = fid,
                ) {
                    Text("Body")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let pill_id = surface.store().find_by_test_id("close-docks-pill").expect("dock mounted");
    let pill_dbg = surface.store().try_row::<DebugId>(pill_id).expect("dock debug id");
    assert_eq!(pill_dbg.id(), "ks-test-dock-pill");

    let sheet_id = surface.store().find_by_test_id("close-docks-sheet").expect("sheet open");
    let mut batch = EventBatchBuf::new();
    batch.push_custom(SurfaceId::ROOT, sheet_id, TimestampUs(10_000), "close", b"");
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert_eq!(docked_count.get(), 1, "Escape/backdrop close with mounted dock must dock");
    assert_eq!(closed_count.get(), 0, "Escape/backdrop close with mounted dock must not destroy draft");
    assert_eq!(
        last_focus.borrow().as_deref(),
        Some("ks-test-dock-pill"),
        "focus must return to SheetDock id when docking"
    );
}

#[test]
fn dock_drag_up_cancel_returns_to_dock_even_past_open_threshold() {
    let is_open = Rc::new(Cell::new(false));
    let is_open_c = Rc::clone(&is_open);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open_sig = Signal::new(false);
        let dock = use_sheet_dock("cancel-dock-draft");
        dock.set_docked(true);
        let is_open_c = Rc::clone(&is_open_c);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                SheetDock(
                    dock: dock,
                    floating: true,
                    test_id: "cancel-dock-pill",
                    on_press: move |()| open_sig.set(true),
                ) {
                    Text("Draft")
                }
                Sheet(
                    open: open_sig,
                    edge: SheetEdge::Bottom,
                    dock: dock,
                    detents: vec![SheetDetent::Full],
                    viewport_extent: 800.0,
                    test_id: "cancel-dock-sheet",
                    on_open_change: move |next: bool| {
                        is_open_c.set(next);
                        open_sig.set(next);
                    },
                ) {
                    Text("Body")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let dock_id = surface.store().find_by_test_id("cancel-dock-pill").expect("dock mounted");
    let ptr = |ev: InteractionEvent, ts: u64, y: f32, buttons: u16| PointerEventInput {
        surface: SurfaceId::ROOT,
        node: dock_id,
        timestamp: TimestampUs(ts),
        event: ev,
        x: 200.0,
        y,
        pointer_id: 1,
        buttons,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        primary: true,
        flags: EventFlags::EMPTY,
        norm: None,
    };
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(ptr(InteractionEvent::PointerDown, 1_000, 770.0, 1));
    drag.push_pointer(ptr(InteractionEvent::PointerMove, 17_000, 460.0, 1));
    assert!(surface.dispatch_events(drag.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();
    assert!(surface.store().find_by_test_id("cancel-dock-sheet").is_some());

    let mut cancel = EventBatchBuf::new();
    cancel.push_pointer(ptr(InteractionEvent::PointerCancel, 33_000, 460.0, 0));
    assert!(surface.dispatch_events(cancel.as_validated()));
    surface.commit_to(FrameId(3), &mut headless).unwrap();

    assert!(!is_open.get(), "PointerCancel mid drag-up must never commit sheet open");
    assert!(
        surface.store().find_by_test_id("cancel-dock-sheet").is_none(),
        "cancelled drag-up must return cleanly to docked closed state"
    );
}

#[test]
fn bottom_sheet_consumes_keyboard_insets_and_non_draggable_dock_uses_pointer_cursor() {
    let bottom_child_kb = Rc::new(Cell::new(-1.0f32));
    let side_child_kb = Rc::new(Cell::new(-1.0f32));
    let b_kb = Rc::clone(&bottom_child_kb);
    let s_kb = Rc::clone(&side_child_kb);

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = LocalSignal::new(true);
        let dock_static = use_sheet_dock("static-dock");
        let dock_drag = use_sheet_dock("drag-dock");
        let b_kb = StoredValue::new(Rc::clone(&b_kb));
        let s_kb = StoredValue::new(Rc::clone(&s_kb));
        let kb = KeyboardInsets {
            height: 300.0,
            flags: KeyboardInsetFlags::VISIBLE,
            ..Default::default()
        };
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                {TraitValueScope::<KeyboardInsets, _>::new(move || kb, view! {
                    Sheet(open: open, edge: SheetEdge::Bottom, test_id: "kb-bottom-sheet") {
                        Node() {
                            Text(move || {
                                let _ = b_kb.try_with(|c| c.set(use_keyboard_insets().height));
                                "Bottom"
                            })
                        }
                    }
                    Sheet(open: open, edge: SheetEdge::Leading, test_id: "kb-side-sheet") {
                        Node() {
                            Text(move || {
                                let _ = s_kb.try_with(|c| c.set(use_keyboard_insets().height));
                                "Side"
                            })
                        }
                    }
                })}
                SheetDock(
                    dock: dock_static,
                    draggable: false,
                    test_id: "non-drag-dock",
                    on_press: move |()| {},
                ) {
                    Text("Tap only")
                }
                SheetDock(
                    dock: dock_drag,
                    draggable: true,
                    test_id: "drag-dock",
                    on_press: move |()| {},
                ) {
                    Text("Draggable")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    assert_eq!(bottom_child_kb.get(), 0.0, "bottom Sheet must consume KeyboardInsets for descendants");
    assert_eq!(side_child_kb.get(), 300.0, "side Sheet must preserve outer KeyboardInsets");

    let static_id = surface.store().find_by_test_id("non-drag-dock").expect("static dock");
    let drag_id = surface.store().find_by_test_id("drag-dock").expect("drag dock");
    assert_eq!(
        surface.store().try_row::<Interaction>(static_id).map(|i| i.cursor()),
        Some(CursorKind::Pointer),
        "non-draggable clickable SheetDock must use cursor-pointer"
    );
    assert_eq!(
        surface.store().try_row::<Interaction>(drag_id).map(|i| i.cursor()),
        Some(CursorKind::Grab),
        "draggable SheetDock must use cursor-grab"
    );
}

#[test]
fn vetoed_close_marks_html_semantics_dirty_to_resync_web_dialog() {
    use nativeview_store::NvTable;
    use nativeview_web_html::HtmlSemantics;

    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, || {
        let open = LocalSignal::new(true);
        view! {
            ThemeProvider(theme: Theme::LIGHT) {
                Sheet(open: open, dismissible: false, test_id: "veto-sheet") {
                    Text("Locked")
                }
            }
        }
    });
    let mut headless = HeadlessBackend::new();
    surface.commit_to(FrameId(1), &mut headless).unwrap();

    let sheet_id = surface.store().find_by_test_id("veto-sheet").expect("sheet mounted");
    let mut batch = EventBatchBuf::new();
    batch.push_custom(SurfaceId::ROOT, sheet_id, TimestampUs(20_000), "close", b"");
    assert!(surface.dispatch_events(batch.as_validated()));
    surface.commit_to(FrameId(2), &mut headless).unwrap();

    assert!(
        surface.last_changes().touched.contains(&sheet_id),
        "vetoed close must touch sheet node so web-html re-syncs showModal()"
    );
    assert!(
        surface.store().has::<HtmlSemantics>(sheet_id),
        "sheet retains HtmlSemantics dialog row"
    );
    let html_dirty = surface
        .last_changes()
        .tables
        .iter()
        .any(|tc| tc.slot == HtmlSemantics::slot() && tc.nodes.contains(&sheet_id));
    assert!(
        html_dirty,
        "vetoed close must mark HtmlSemantics dirty so web-html re-runs sync_connected -> showModal()"
    );
}
